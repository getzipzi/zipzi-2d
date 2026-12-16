use super::setup;
use crate::docking::LayoutConfig;
use gpui_kit::component::dock::{DockPlacement, PanelId};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ScrollDelta, ScrollEvent, TestAppContext, point, px,
};
use zipzi_editor_core::{CommandId, PanelKind, ToolId, WorkspaceKind};

#[gpui_kit::test]
fn changing_layout_without_a_brush_does_not_create_brush_controls(cx: &mut TestAppContext) {
    let _setup = setup(cx);
    let (window, editor) = cx.update(|cx| {
        cx.global_mut::<crate::settings::Settings>()
            .set_workspace(WorkspaceKind::Animation)
            .unwrap();
        crate::host::open_test_window(
            crate::workspace::title_bar::window_options(),
            cx,
            |window, cx| cx.new(|cx| crate::EditorView::new(window, cx)),
        )
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let view = editor.read(cx);
        assert_eq!(view.editor.workspace(), WorkspaceKind::Animation);
        let dock = view.dock.as_ref().unwrap();
        assert!(
            dock.viewport_surfaces()
                .all(|surface| surface.read(cx).brush_bar_id().is_none())
        );
        let animation = dock.active_viewport().clone();

        editor.update(cx, |view, cx| {
            view.switch_workspace(WorkspaceKind::Modeling, window, cx);
        });
        let modeling = editor
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .active_viewport()
            .clone();
        assert!(modeling.read(cx).brush_bar_id().is_none());
        editor.update(cx, |view, cx| {
            view.switch_workspace(WorkspaceKind::Animation, window, cx);
        });
        assert!(modeling.read(cx).brush_bar_id().is_none());
        assert!(animation.read(cx).brush_bar_id().is_none());
    })
    .unwrap();
}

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
        crate::host::open_test_window(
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
fn switching_layout_preserves_setup_tools_and_per_layout_viewports(cx: &mut TestAppContext) {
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
        assert!(window.try_find("tool_select").is_some());
        assert!(window.try_find("tool_lasso").is_some());
        assert!(window.try_find("tool_brush_select").is_some());
        assert!(window.try_find("tool_glue").is_some());
        assert!(window.try_find("tool_manual_mesh").is_some());
        assert!(window.try_find("draw-bone-chain").is_some());
        assert!(window.try_find("animation-timeline").is_some());
        assert!(window.try_find("AnimationMotions").is_some());
        assert!(window.try_find("properties-panel").is_some());
        assert!(window.try_find("animation-open-parameters").is_none());
        let motions = window.find("AnimationMotions").bounds();
        assert!(window.try_find("AnimationExpressions").is_none());
        let info = window.find("properties-panel").bounds();
        let canvas_bounds = window.find("canvas-body").bounds();
        let playback = window.find("animation-timeline").bounds();
        assert!(motions.right() <= playback.left());
        assert!(canvas_bounds.bottom() <= motions.top());
        assert!(playback.right() >= info.right());
        assert!(info.bottom() <= playback.top());
        assert!(canvas_bounds.bottom() <= playback.top());
        assert!(window.find("AnimationMotions").visible());
        assert!(playback.left() + px(40.) < canvas_bounds.left());
        assert!(info.left() >= canvas_bounds.right());
        assert!(info.size.width <= px(308.));
        let deformer = window.find("deformer-tree-panel").bounds();
        let parameters = window.find("parameters-panel").bounds();
        assert_eq!(deformer.left(), parameters.left());
        assert_eq!(deformer.right(), parameters.right());
        assert!(deformer.bottom() <= parameters.top());
        assert!(parameters.right() <= canvas_bounds.left());
        let timeline_header = window.find("timeline-header").bounds();
        let collapse = window.find("dock-toggle-Bottom").bounds();
        assert!(timeline_header.right() <= collapse.left());
        assert!((playback.right() - collapse.right()).abs() < px(10.));
        window.click("dock-toggle-Bottom", cx);
        window.render_frame(cx);
        assert!(window.try_find("animation-timeline").is_none());
        let dock = window.find("editor-bottom-dock").bounds();
        let expand = window.find("dock-toggle-Bottom").bounds();
        assert!((dock.right() - expand.right()).abs() < px(10.));
        window.click("dock-toggle-Bottom", cx);
        window.render_frame(cx);
        assert!(window.find("animation-timeline").visible());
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
        assert!(window.try_find("animation-play-pause").is_none());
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
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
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
fn middle_button_trackpad_and_hand_tool_pan_both_layouts_in_setup(cx: &mut TestAppContext) {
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
                ScrollEvent {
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
                    zipzi_editor_core::ViewportPoint {
                        x: navigated.x + 12.,
                        y: navigated.y + 8.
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
            ScrollEvent {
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
                    .is_some()
            );
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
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
        .read::<LayoutConfig>("layout-function-modeling.json")
        .unwrap()
        .unwrap();
    let animation = store
        .read::<LayoutConfig>("layout-function-animation.json")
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
    std::fs::write(store.root().join("layout-function-animation.json"), "{").unwrap();
    // The retired layout is ignored, even when malformed.
    std::fs::write(store.root().join("layout.json"), "{").unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        window.simulate_next_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::PartsTree, window, cx)
        });
        window.render_frame(cx);
        window.click("edit-function", cx);
        window.render_frame(cx);
        let target = harness.view.read(cx).editor.edit_target();
        assert_eq!(target, zipzi_editor_core::EditTarget::ChooseFunction);
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        assert!(harness.view.read(cx).feedback.error.is_some());
        assert_eq!(harness.view.read(cx).editor.edit_target(), target);
        assert!(window.try_find("animation-timeline").is_some());
        window.click("workspace-modeling", cx);
        window.render_frame(cx);
        harness.view.read_with(cx, |view, cx| {
            assert_eq!(view.editor.edit_target(), target);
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
        crate::host::open_test_window(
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
        let (document, _assets) = super::document_fixture::animation_document().unwrap();
        let mut editor = zipzi_editor_core::Editor::from_document(document);
        editor.set_workspace(WorkspaceKind::Animation).unwrap();
        let motion = editor.document().unwrap().motion_resources()[0]
            .selection
            .clone();
        editor
            .select_motion(editor.active_id().unwrap(), motion)
            .unwrap();
        view.update(cx, |view, cx| {
            view.replace_editor(editor, cx);
            view.redraw(cx);
        });
        window.render_frame(cx);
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

pub(super) fn reset_from_window_menu(
    command: CommandId,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let menus = cx.get_menus().expect("application menus");
    let menu = menus
        .iter()
        .find(|menu| menu.name == crate::t!("menu.window").as_ref())
        .expect("Window menu");
    let label = crate::t!(command.spec().label);
    let action = menu
        .items
        .iter()
        .find_map(|item| {
            if let gpui_kit::OwnedMenuItem::Action {
                name,
                action,
                disabled: false,
                ..
            } = item
                && name == label.as_ref()
            {
                Some(action.boxed_clone())
            } else {
                None
            }
        })
        .expect("enabled layout reset in Window menu");
    window.dispatch_action(action, cx);
}

#[gpui_kit::test]
fn window_menu_resets_both_workspaces_and_remembers_the_preset(cx: &mut TestAppContext) {
    use crate::docking::LayoutPreset;
    use crate::settings::Settings;
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, cx| {
        // Initialize both workspaces before choosing a preset.
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        window.click("workspace-modeling", cx);
        window.render_frame(cx);
    })
    .unwrap();
    for (choice, preset) in [
        (CommandId::ApplySpineLayout, LayoutPreset::Spine),
        (CommandId::ApplyLive2dLayout, LayoutPreset::Live2d),
    ] {
        cx.update_window(harness.window, |_, window, cx| {
            assert!(window.try_find("workspace-layout-picker").is_none());
            reset_from_window_menu(choice, window, cx);
        })
        .unwrap();
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            let settings = cx.global::<Settings>();
            assert_eq!(settings.layout_preset, Some(preset));
            let store = settings.store.clone();
            for workspace in WorkspaceKind::ALL {
                let name = match workspace {
                    WorkspaceKind::Animation => "layout-function-animation.json",
                    WorkspaceKind::Modeling => "layout-function-modeling.json",
                };
                let layout = store.read::<LayoutConfig>(name).unwrap().unwrap().layout;
                crate::docking::validate_layout(&layout, workspace).unwrap();
                let driver = if preset == LayoutPreset::Spine {
                    "BoneTree"
                } else {
                    "Deformers"
                };
                let left = &layout.center.children[0];
                if workspace == WorkspaceKind::Modeling {
                    assert_eq!(left.children[0].children[0].panel_name, driver);
                    assert_eq!(left.children[1].children[0].panel_name, "PartsTree");
                } else {
                    let hierarchy = if preset == LayoutPreset::Live2d {
                        assert_eq!(left.info.axis(), Some(gpui_kit::Axis::Vertical));
                        assert_eq!(left.children[1].children[0].panel_name, "Parameters");
                        assert_eq!(layout.center.children[2].children.len(), 1);
                        &left.children[0]
                    } else {
                        left
                    };
                    assert_eq!(hierarchy.info.active_index(), Some(0));
                    assert_eq!(
                        hierarchy
                            .children
                            .iter()
                            .map(|panel| panel.panel_name.as_str())
                            .collect::<Vec<_>>(),
                        [driver, "PartsTree", "DrawOrder"],
                    );
                    let bottom = layout.bottom_dock.as_ref().unwrap().panel();
                    assert_eq!(bottom.info.axis(), Some(gpui_kit::Axis::Horizontal));
                    let widths = bottom.info.sizes().unwrap();
                    let window_width = window.viewport_size().width;
                    assert!((widths[0] - window_width * 0.16).abs() < px(1.));
                    assert_eq!(
                        bottom.children[0].children[0].panel_name,
                        "AnimationMotions"
                    );
                    assert_eq!(
                        bottom.children[1].children[0].panel_name,
                        "AnimationTimeline"
                    );
                }
            }
            window.click("workspace-animation", cx);
            window.render_frame(cx);
            let (area, driver, draw_order) = harness.view.read_with(cx, |view, cx| {
                let dock = view.dock.as_ref().unwrap();
                let (driver, kind) = if preset == LayoutPreset::Spine {
                    (&dock.bone_tree, PanelKind::BoneTree)
                } else {
                    (&dock.deformer_tree, PanelKind::Deformers)
                };
                assert!(dock.displayed(kind, cx));
                assert!(!dock.displayed(PanelKind::PartsTree, cx));
                assert!(window.try_find("dock-fold-PartsTree").is_none());
                assert!(window.try_find("dock-fold-Constraints").is_none());
                (
                    dock.area.clone(),
                    PanelId::from(driver.entity_id()),
                    PanelId::from(dock.document_panels[&PanelKind::DrawOrder].entity_id()),
                )
            });
            let group = area
                .read(cx)
                .layout(DockPlacement::Center)
                .unwrap()
                .find_panel_node(driver)
                .unwrap();
            window.click(format!("dock-selector-{}", group.as_u64()), cx);
            window.render_frame(cx);
            window.click(format!("dock-select-{draw_order:?}"), cx);
            window.render_frame(cx);
            assert!(
                harness
                    .view
                    .read(cx)
                    .dock
                    .as_ref()
                    .unwrap()
                    .displayed(PanelKind::DrawOrder, cx)
            );

            // Closing and reopening a hierarchy tab should put it back in the group.
            harness.view.update(cx, |view, cx| {
                view.run_command(CommandId::DrawOrder, window, cx);
                assert!(
                    !view
                        .dock
                        .as_ref()
                        .unwrap()
                        .contains(PanelKind::DrawOrder, cx)
                );
                view.run_command(CommandId::DrawOrder, window, cx);
            });
            let tree = area.read(cx).layout(DockPlacement::Center).unwrap();
            assert_eq!(
                tree.find_panel_node(draw_order),
                tree.find_panel_node(driver)
            );

            window.click("workspace-modeling", cx);
            window.render_frame(cx);
            let dock = harness.view.read(cx).dock.as_ref().unwrap();
            assert!(dock.displayed(
                if preset == LayoutPreset::Spine {
                    PanelKind::Constraints
                } else {
                    PanelKind::Parameters
                },
                cx
            ));
            assert_eq!(
                Settings::from_store(store, cx.keyboard_mapper().as_ref()).layout_preset,
                Some(preset)
            );
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn function_editor_draw_order(cx: &mut TestAppContext) {
    use super::canvas::common::present_motion;
    use zipzi_editor_core::{AnimationEvaluator, Document, ObjectKind, ObjectRef};

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (document, _) = Document::import_spine(&path).unwrap();
    let motion = document.motion_resources()[0].selection.clone();
    let modified = document.modified();
    let base = document.skeletal_document();
    let rig = base.rig().unwrap();
    let slots: Vec<_> = rig.slots.iter().map(|slot| slot.id.clone()).collect();
    let sprite = format!("draw-order-{}", slots[0]);
    let empty = format!("draw-order-{}", slots[1]);
    let harness = super::setup_function_document(cx, document, tempfile::tempdir().unwrap());
    let mut evaluator = AnimationEvaluator::default();
    cx.update_window(harness.window, |_, window, cx| {
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        let document = harness.view.read(cx).editor.active_id().unwrap();
        harness.view.update(cx, |view, cx| {
            view.editor.select_motion(document, motion.clone()).unwrap();
            view.editor.seek_animation(document, 0.25).unwrap();
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::DrawOrder, None, window, cx);
            present_motion(view, cx, &mut evaluator);
        });
        window.render_frame(cx);
        let sprite_first =
            window.find(sprite.clone()).bounds().top() < window.find(empty.clone()).bounds().top();
        assert!(window.try_find(format!("{sprite}-value")).is_none());

        #[cfg(feature = "bench-instrumentation")]
        {
            let panel = harness.view.read(cx).dock.as_ref().unwrap().document_panels
                [&PanelKind::DrawOrder]
                .entity_id();
            let capture = zipzi_core::benchmark::Capture::start();
            for _ in 0..2 {
                gpui_kit::App::notify(cx, panel);
                window.render_frame(cx);
            }
            let stages = capture.finish();
            assert_eq!(
                stages.get("core.prepare_evaluation").map_or(0, |s| s.calls),
                0
            );
            assert_eq!(stages["ui.draw_order_rows"].calls, 2);
            eprintln!("Draw Order warm redraws {stages:?}");
        }

        harness.view.update(cx, |view, _| {
            view.editor.seek_animation(document, 0.75).unwrap()
        });
        window.render_frame(cx);
        assert_eq!(
            sprite_first,
            window.find(sprite.clone()).bounds().top() < window.find(empty.clone()).bounds().top(),
        );
        harness.view.update(cx, |view, cx| {
            present_motion(view, cx, &mut evaluator);
        });
        window.render_frame(cx);
        assert_ne!(
            sprite_first,
            window.find(sprite.clone()).bounds().top() < window.find(empty.clone()).bounds().top(),
        );
        window.click(format!("{sprite}-name"), cx);
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor.active_inspection().unwrap().object(),
                Some(ObjectRef::new(ObjectKind::Slot, &slots[0]))
            );
            let animation = view.editor.animation().unwrap();
            assert_eq!(animation.time, 0.75);
            assert_eq!(animation.motion.as_ref(), Some(&motion));
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (0, 0));
            assert_eq!(doc.modified(), modified);
            assert_eq!(
                doc.skeletal_document().evaluation_layout_id(),
                base.evaluation_layout_id()
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn camera_and_display_settings_follow_document_and_workspace_across_presets(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{ViewState, ViewportPoint};

    let harness = setup(cx);
    let first = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id().unwrap());
    let change_view = |view: &mut crate::EditorView, zoom, x| {
        let binding = view.editor.primary_viewport_binding().unwrap();
        view.editor.set_viewport_zoom(binding, zoom, None).unwrap();
        view.editor
            .pan_viewport(binding, ViewportPoint { x, y: 8. })
            .unwrap();
        view.editor.view()
    };
    cx.update_window(harness.window, |_, window, cx| {
        let modeling = harness
            .view
            .update(cx, |view, _| change_view(view, 3., 36.));
        window.click("btn_transparency_grid", cx);
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        assert_eq!(window.find("btn_transparency_grid").checked(), Some(false));
        window.click("btn_transparency_grid", cx);
        let animation = harness.view.update(cx, |view, cx| {
            let animation = change_view(view, 0.7, -17.);
            view.run_command(CommandId::ApplySpineLayout, window, cx);
            animation
        });
        window.render_frame(cx);
        assert_eq!(harness.view.read(cx).editor.view(), animation);
        assert_eq!(window.find("btn_transparency_grid").checked(), Some(true));

        harness
            .view
            .update(cx, |view, cx| view.run_command(CommandId::New, window, cx));
        window.render_frame(cx);
        assert_ne!(harness.view.read(cx).editor.active_id(), Some(first));
        assert_eq!(window.find("btn_transparency_grid").checked(), Some(false));
        assert_eq!(harness.view.read(cx).editor.view(), ViewState::default());
        harness
            .view
            .update(cx, |view, cx| view.activate_document(first, window, cx));
        window.render_frame(cx);
        assert_eq!(harness.view.read(cx).editor.view(), animation);
        assert_eq!(window.find("btn_transparency_grid").checked(), Some(true));
        window.click("workspace-modeling", cx);
        window.render_frame(cx);
        assert_eq!(harness.view.read(cx).editor.view(), modeling);
        assert_eq!(window.find("btn_transparency_grid").checked(), Some(true));
    })
    .unwrap();
}

#[gpui_kit::test]
fn function_editor_restores_both_layouts_in_a_new_window(cx: &mut TestAppContext) {
    use gpui_kit::{Bounds, WindowBounds, WindowOptions, size};
    use zipzi_editor_core::EditTarget;
    let _setup = setup(cx);
    let open = |cx: &mut gpui_kit::App| {
        crate::host::open_test_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(820.), px(540.)),
                ))),
                ..crate::workspace::title_bar::window_options()
            },
            cx,
            |w, cx| cx.new(|cx| crate::EditorView::new(w, cx)),
        )
        .unwrap()
    };
    let store = cx.update(|cx| cx.global::<crate::settings::Settings>().store.clone());
    for pass in 0..3 {
        let reopen = pass != 0;
        if pass == 1 {
            // Use the actual saved dock trees as the two pre-migration files.
            for layout in ["modeling", "animation"] {
                std::fs::rename(
                    store.root().join(format!("layout-function-{layout}.json")),
                    store.root().join(format!("layout-{layout}.json")),
                )
                .unwrap();
            }
        }
        let (window, view) = cx.update(open);
        cx.update_window(window, |_, w, cx| {
            w.activate_window();
            view.update(cx, |v, cx| {
                v.dismiss_welcome(w, cx);
                v.editor.new_document().unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            w.simulate_next_frame(cx);
            assert_eq!(view.read(cx).editor.workspace(), WorkspaceKind::Modeling);
            assert_eq!(
                view.read(cx).editor.edit_target(),
                EditTarget::ChooseFunction
            );
            for id in ["edit-setup", "edit-function", "edit-choose-function"] {
                let button = w.find(id);
                assert!(
                    button.visible() && button.bounds().right() <= px(820.),
                    "{id}"
                );
            }
            if reopen {
                assert!(
                    view.read(cx)
                        .dock
                        .as_ref()
                        .unwrap()
                        .contains(PanelKind::AnimationTimeline, cx)
                );
            } else {
                view.update(cx, |v, cx| {
                    v.show_panel(PanelKind::AnimationTimeline, w, cx)
                });
                w.render_frame(cx);
                w.simulate_next_frame(cx);
            }
            w.click("edit-setup", cx);
            w.render_frame(cx);
            assert_eq!(view.read(cx).editor.edit_target(), EditTarget::Setup);
            w.click("workspace-animation", cx);
            w.render_frame(cx);
            assert_eq!(view.read(cx).editor.edit_target(), EditTarget::Setup);
            assert_eq!(view.read(cx).editor.workspace(), WorkspaceKind::Animation);
            if reopen {
                assert!(
                    view.read(cx)
                        .dock
                        .as_ref()
                        .unwrap()
                        .contains(PanelKind::Constraints, cx)
                );
            } else {
                view.update(cx, |v, cx| v.show_panel(PanelKind::Constraints, w, cx));
                w.render_frame(cx);
                w.simulate_next_frame(cx);
            }
            w.click("edit-function", cx);
            w.render_frame(cx);
            w.click("workspace-modeling", cx);
            w.render_frame(cx);
            w.simulate_next_frame(cx);
            assert_eq!(
                view.read(cx).editor.edit_target(),
                EditTarget::ChooseFunction
            );
            assert_eq!(
                view.read(cx).editor.document().unwrap().history_lengths(),
                (0, 0)
            );
            assert!(view.read(cx).feedback.error.is_none());
        })
        .unwrap();
        cx.run_until_parked();
        if reopen {
            for layout in ["modeling", "animation"] {
                assert!(store.root().join(format!("layout-{layout}.json")).exists());
                assert!(
                    store
                        .root()
                        .join(format!("layout-function-{layout}.json"))
                        .exists()
                );
            }
        }
    }
}
