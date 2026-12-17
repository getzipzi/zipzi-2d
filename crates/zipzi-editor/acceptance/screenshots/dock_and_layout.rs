use super::super::{fixture, harness::Harness};
use super::common::save;
use crate::{i18n, theme};
use gpui_kit::{BorrowAppContext as _, point, px, test::TestWindowExt};
use zipzi_editor_core::Editor;

pub(crate) fn compact_popup_screenshots(directory: &std::path::Path) -> anyhow::Result<()> {
    use crate::settings::{Settings, UiScale};
    use crate::theme::ColorTheme;
    for (mode, locale, appearance) in [
        (ColorTheme::Dark, "en", "dark"),
        (ColorTheme::Light, "zh-CN", "light-zh"),
        (ColorTheme::VsCodeDarkModern, "en", "vscode-dark-modern"),
        (
            ColorTheme::VsCodeLightModern,
            "zh-CN",
            "vscode-light-modern",
        ),
    ] {
        let mut harness = Harness::new()?;
        for scale in UiScale::ALL {
            harness
                .cx
                .update_window(harness.window, |_, window, _| window.activate_window())?;
            i18n::activate(Some(locale));
            harness.cx.update(|cx| {
                cx.update_global::<Settings, _>(|settings, _| {
                    settings.set_ui_scale(scale).unwrap()
                });
                theme::change(mode, cx);
            });
            harness.view.update(&mut harness.cx, |_, cx| cx.notify());
            harness.capture()?;
            let name = format!(
                "compact-popup-{appearance}-{}",
                scale.label().trim_end_matches('%')
            );
            harness.cx.update_window(harness.window, |_, window, cx| {
                window.click("project-select", cx);
            })?;
            save(
                &harness.capture()?,
                directory,
                &format!("{name}-projects.png"),
            )?;
            harness.cx.update_window(harness.window, |_, window, cx| {
                window.press("escape", cx);
            })?;
            harness.capture()?;
            harness.cx.update_window(harness.window, |_, window, cx| {
                window.click("workspace-layout-menu", cx);
                // The first entry opens an Add Panel submenu.
                window.within("popup-menu").hover(0usize, cx);
                window.render_frame(cx);
                let row = window
                    .within("submenu")
                    .within("popup-menu")
                    .find(0usize)
                    .bounds();
                anyhow::ensure!(
                    (row.size.height - px(20. * scale.factor())).abs() <= px(0.5),
                    "Submenu density at {}: {row:?}",
                    scale.label()
                );
                Ok::<_, anyhow::Error>(())
            })??;
            save(
                &harness.capture()?,
                directory,
                &format!("{name}-submenu.png"),
            )?;
            harness.cx.update_window(harness.window, |_, window, cx| {
                window.press("escape", cx);
            })?;
            harness.capture()?;
            harness.cx.update_window(harness.window, |_, window, cx| {
                harness.view.update(cx, |view, cx| {
                    view.run_command(zipzi_editor_core::CommandId::CreateParameter, window, cx);
                });
            })?;
            harness.capture()?;
            for (id, suffix) in [
                ("property-select-kind", "select"),
                ("property-select-group_id", "search-select"),
            ] {
                harness.cx.update_window(harness.window, |_, window, cx| {
                    let bounds = window.find(id).bounds();
                    let input_height = window.find("property-input-name").bounds().size.height;
                    anyhow::ensure!(
                        (bounds.size.height - input_height).abs() <= px(0.5),
                        "Select density at {}: {bounds:?}",
                        scale.label()
                    );
                    window.click(id, cx);
                    Ok::<_, anyhow::Error>(())
                })??;
                save(
                    &harness.capture()?,
                    directory,
                    &format!("{name}-{suffix}.png"),
                )?;
                harness
                    .cx
                    .update_window(harness.window, |_, window, cx| window.press("escape", cx))?;
            }
            harness
                .cx
                .update_window(harness.window, |_, window, cx| window.press("escape", cx))?;
            harness.capture()?;
        }
    }
    i18n::activate(Some("en"));
    Ok(())
}

/// Hold evaluation so this captures the actual transition, even on fast GPUs.
fn mode_switch_screenshot(directory: &std::path::Path) -> anyhow::Result<()> {
    let mut h = Harness::with_size(1280., 840.)?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.dispatch_action(
            Box::new(crate::actions::SetLanguage {
                language: Some("zh-CN".into()),
            }),
            cx,
        );
        h.view.update(cx, |v, cx| {
            v.show_panel(zipzi_editor_core::PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
    })?;
    let before = h.capture()?;
    let canvas = h.canvas_image(&before)?;
    let header_id = h.cx.update_window(h.window, |_, _, cx| {
        let dock = h.view.read(cx).dock.as_ref().unwrap();
        let tree = dock
            .area
            .read(cx)
            .layout(gpui_kit::component::dock::DockPlacement::Center)
            .unwrap();
        let node = tree.find_panel_node(dock.viewport_panel_id()).unwrap();
        format!("dock-header-{}", node.as_u64())
    })?;
    let header = h.element_image(&before, &header_id)?;
    h.cx.update_window(h.window, |_, w, cx| {
        assert_eq!(w.find("edit-setup").label(), Some("建模"));
        assert_eq!(w.find("edit-function").label(), Some("动画"));
        h.view.update(cx, |v, _| {
            v.presentation.animation_worker = None;
        });
        w.click("edit-function", cx);
        w.render_frame(cx);
        assert!(w.find("canvas-held-image").visible());
    })?;
    let pending = h.cx.capture_screenshot(h.window)?;
    save(&before, directory, "mode-setup.png")?;
    save(&pending, directory, "mode-animate-pending.png")?;
    anyhow::ensure!(
        header == h.element_image(&pending, &header_id)?,
        "Viewport header changed before the new frame arrived"
    );
    let held = h.canvas_image(&pending)?;
    anyhow::ensure!(
        held.dimensions() == canvas.dimensions(),
        "Mode switch resized canvas"
    );
    // Ignore the tool strip. The scene itself should remain pixel-identical.
    let center = |image: &image::RgbaImage| {
        image::imageops::crop_imm(
            image,
            image.width() / 10,
            image.height() / 10,
            image.width() * 8 / 10,
            image.height() * 8 / 10,
        )
        .to_image()
    };
    let original = center(&canvas);
    anyhow::ensure!(
        original.pixels().any(|p| p != original.get_pixel(0, 0)),
        "Empty fixture"
    );
    anyhow::ensure!(
        center(&held) == original,
        "Canvas changed before the new frame arrived"
    );
    Ok(())
}

pub(crate) fn titlebar_screenshots(directory: &std::path::Path) -> anyhow::Result<()> {
    use gpui_kit::component::ThemeMode;
    mode_switch_screenshot(directory)?;
    for (mode, locale, appearance) in [
        (ThemeMode::Dark, "en", "dark"),
        (ThemeMode::Light, "zh-CN", "light-zh"),
    ] {
        let mut harness = Harness::new()?;
        i18n::activate(Some(locale));
        harness.cx.update(|cx| theme::change(mode, cx));
        harness.cx.update_window(harness.window, |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                let first = view.editor.active_id().unwrap();
                view.editor.new_document().unwrap();
                view.editor.new_document().unwrap();
                view.editor.activate(first).unwrap();
                view.editor
                    .execute(zipzi_editor_core::EditorCommand::CreateParameter(
                        zipzi_editor_core::ParameterDraft {
                            name: "Test".into(),
                            runtime_id: "ParamTest".into(),
                            minimum: -1.,
                            maximum: 1.,
                            default_value: 0.,
                            ..Default::default()
                        },
                    ))
                    .unwrap();
                view.refresh_document(window, cx);
            });
        })?;
        save(
            &harness.capture()?,
            directory,
            &format!("titlebar-{appearance}.png"),
        )?;
        harness.cx.update_window(harness.window, |_, window, cx| {
            window.click("project-select", cx)
        })?;
        save(
            &harness.capture()?,
            directory,
            &format!("titlebar-{appearance}-projects.png"),
        )?;
        harness.cx.update_window(harness.window, |_, window, cx| {
            window.press("escape", cx);
            harness.view.update(cx, |view, cx| {
                view.replace_editor(Editor::empty(), cx);
                view.refresh_document(window, cx);
            });
        })?;
        save(
            &harness.capture()?,
            directory,
            &format!("titlebar-{appearance}-empty.png"),
        )?;
        harness.cx.update_window(harness.window, |_, window, cx| {
            window.click("project-select", cx)
        })?;
        save(
            &harness.capture()?,
            directory,
            &format!("titlebar-{appearance}-empty-menu.png"),
        )?;
    }
    i18n::activate(Some("en"));
    Ok(())
}

pub(crate) fn compact_screenshots(directory: &std::path::Path) -> anyhow::Result<()> {
    use crate::settings::{Settings, UiScale};
    use crate::theme::ColorTheme;
    use gpui_kit::component::dock::{DockPlacement, PaneNode, PaneRef};
    fn groups(node: &PaneNode, result: &mut Vec<u64>) {
        match node.kind() {
            PaneRef::Tabs { .. } => result.push(node.id().as_u64()),
            PaneRef::Split { children, .. } => {
                for child in children {
                    groups(child, result);
                }
            }
        }
    }
    let mut harness = Harness::new()?;
    let (mut document, assets) = fixture::sample_document()?;
    for index in 0..3 {
        document.create_parameter(zipzi_editor_core::ParameterDraft {
            name: format!("Parameter {index}"),
            runtime_id: format!("Param{index}"),
            minimum: -1.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })?;
    }
    harness._assets = assets;
    harness.view.update(&mut harness.cx, |view, cx| {
        view.replace_editor(Editor::from_document(document), cx);
        view.redraw(cx);
    });
    let mut metrics = Vec::new();
    for scale in UiScale::ALL {
        for (mode, locale, appearance) in [
            (ColorTheme::Dark, "en", "dark"),
            (ColorTheme::Light, "zh-CN", "light-zh"),
            (ColorTheme::VsCodeDarkModern, "en", "vscode-dark-modern"),
            (
                ColorTheme::VsCodeLightModern,
                "zh-CN",
                "vscode-light-modern",
            ),
        ] {
            i18n::activate(Some(locale));
            harness.cx.update(|cx| {
                cx.update_global::<Settings, _>(|settings, _| {
                    settings.set_ui_scale(scale).unwrap()
                });
                theme::change(mode, cx);
            });
            harness.view.update(&mut harness.cx, |_, cx| cx.notify());
            let screenshot = harness.capture()?;
            let name = format!(
                "compact-{appearance}-{}",
                scale.label().trim_end_matches('%')
            );
            save(&screenshot, directory, &format!("{name}.png"))?;
            let data = harness.cx.update_window(harness.window, |_, window, cx| {
                let display_scale = window.scale_factor();
                let canvas = window.find("canvas-body").bounds();
                let viewport = window.viewport_size();
                let mut nodes = Vec::new();
                let dock = harness.view.read(cx).dock.as_ref().unwrap();
                for placement in [DockPlacement::Center, DockPlacement::Left, DockPlacement::Right, DockPlacement::Bottom] {
                    if let Some(tree) = dock.area.read(cx).layout(placement) { groups(tree.root(), &mut nodes); }
                }
                let mut overflow = 0;
                let headers: Vec<_> = nodes.iter().filter_map(|node| {
                    let id = format!("dock-header-{node}");
                    let header = window.try_find(id.clone())?;
                    if window.within(id.clone()).try_find("panel-header-tools").is_some() { overflow += 1; }
                    let bounds = header.bounds();
                    Some(serde_json::json!({"node": node, "x": bounds.left().as_f32(), "y": bounds.top().as_f32(), "width": bounds.size.width.as_f32(), "height": bounds.size.height.as_f32()}))
                }).collect();
                // A local corner mask must cover real Metal content at every scale.
                let expected = (gpui_kit::Rgba::from(crate::ui::compact::workspace(cx)).r * 255.).round() as u8;
                for x in [(canvas.left().as_f32() * display_scale).ceil() as u32, (canvas.right().as_f32() * display_scale).floor() as u32 - 1] {
                    let pixel = screenshot.get_pixel(x, (canvas.bottom().as_f32() * display_scale).floor() as u32 - 1);
                    anyhow::ensure!(pixel.0[..3].iter().all(|channel| channel.abs_diff(expected) <= 3), "Metal corner leaked at {}: {:?}, canvas={:?}, x={:?}", scale.label(), pixel.0, canvas, x);
                }
                let tree_height = (window.find("parts-tree-panel").bounds().size.height.as_f32() - crate::ui::compact::ROW * scale.factor()).max(0.);
                Ok::<_, anyhow::Error>(serde_json::json!({"scene": name, "logical_window": [viewport.width.as_f32(), viewport.height.as_f32()], "display_scale": display_scale, "ui_scale": scale.factor(), "canvas": {"width": canvas.size.width.as_f32(), "height": canvas.size.height.as_f32(), "area": canvas.size.width.as_f32() * canvas.size.height.as_f32()}, "tree_row_capacity": (tree_height / (crate::ui::compact::ROW * scale.factor())).floor(), "header_overflow_count": overflow, "headers": headers}))
            })??;
            metrics.push(data);
            harness.cx.update_window(harness.window, |_, window, cx| {
                window.hover("tool_lasso", cx);
            })?;
            let hovered = harness.capture()?;
            harness.cx.update_window(harness.window, |_, window, cx| {
                let bounds = window.find("tool_lasso").bounds();
                let display_scale = window.scale_factor();
                for point in [
                    point(bounds.left(), bounds.center().y),
                    point(bounds.right() - px(0.5), bounds.center().y),
                    // The preceding button owns the joined top border.
                    point(bounds.center().x, bounds.top() - px(0.5)),
                    point(bounds.center().x, bounds.bottom() - px(0.5)),
                ] {
                    let x = (point.x.as_f32() * display_scale).floor() as u32;
                    let y = (point.y.as_f32() * display_scale).floor() as u32;
                    anyhow::ensure!(
                        screenshot.get_pixel(x, y) == hovered.get_pixel(x, y),
                        "Toolbar hover changed border at {name} ({x}, {y})"
                    );
                }
                let x = ((bounds.left() + px(4.)).as_f32() * display_scale).floor() as u32;
                let y = ((bounds.top() + px(4.)).as_f32() * display_scale).floor() as u32;
                anyhow::ensure!(
                    screenshot.get_pixel(x, y) != hovered.get_pixel(x, y),
                    "Toolbar hover did not change its fill at {name}"
                );
                window.hover("workspace-titlebar", cx);
                Ok::<_, anyhow::Error>(())
            })??;
            save(&hovered, directory, &format!("{name}-toolbar-hover.png"))?;
            let previous_zoom = harness
                .view
                .read_with(&harness.cx, |view, _| view.editor.view().zoom);
            harness.view.update(&mut harness.cx, |view, cx| {
                view.editor.set_zoom_at(50., None);
                view.redraw(cx);
            });
            let covered = harness.capture()?;
            save(&covered, directory, &format!("{name}-metal-corners.png"))?;
            harness.cx.update_window(harness.window, |_, window, cx| {
                let canvas = window.find("canvas-body").bounds();
                let display_scale = window.scale_factor();
                let expected = (gpui_kit::Rgba::from(crate::ui::compact::workspace(cx)).r * 255.)
                    .round() as u8;
                for x in [
                    (canvas.left().as_f32() * display_scale).ceil() as u32,
                    (canvas.right().as_f32() * display_scale).floor() as u32 - 1,
                ] {
                    let pixel = covered.get_pixel(
                        x,
                        (canvas.bottom().as_f32() * display_scale).floor() as u32 - 1,
                    );
                    anyhow::ensure!(
                        pixel.0[..3]
                            .iter()
                            .all(|channel| channel.abs_diff(expected) <= 3),
                        "Opaque Metal leaked outside rounded canvas at {}: {:?}",
                        scale.label(),
                        pixel.0
                    );
                }
                let inside = covered.get_pixel(
                    ((canvas.left().as_f32() + 8.) * display_scale).floor() as u32,
                    ((canvas.bottom().as_f32() - 8.) * display_scale).floor() as u32,
                );
                anyhow::ensure!(
                    inside.0[1] > inside.0[0].saturating_add(20),
                    "Metal corner fixture did not cover the canvas: {:?}",
                    inside.0
                );
                Ok::<_, anyhow::Error>(())
            })??;
            harness.view.update(&mut harness.cx, |view, cx| {
                view.editor.set_zoom_at(previous_zoom, None);
                view.redraw(cx);
            });
        }
    }
    std::fs::write(
        directory.join("compact-metrics.json"),
        serde_json::to_vec_pretty(&metrics)?,
    )?;
    i18n::activate(Some("en"));
    Ok(())
}

pub(crate) fn dock_screenshots(directory: &std::path::Path) -> anyhow::Result<()> {
    use gpui_kit::component::dock::{DockLayout, DockPlacement, PanelId, panel_handle};
    let mut harness = Harness::new()?;
    save(&harness.capture()?, directory, "dock-workspace.png")?;
    harness.cx.update_window(harness.window, |_, window, cx| {
        let dock = harness.view.read(cx).dock.as_ref().unwrap();
        let node = dock
            .area
            .read(cx)
            .layout(DockPlacement::Center)
            .unwrap()
            .find_panel_node(PanelId::from(dock.part_tree.entity_id()))
            .unwrap();
        window.click(format!("dock-selector-{}", node.as_u64()), cx);
    })?;
    save(&harness.capture()?, directory, "dock-panel-selector.png")?;
    harness
        .cx
        .update_window(harness.window, |_, window, cx| window.press("escape", cx))?;
    harness.cx.update_window(harness.window, |_, window, cx| {
        let dock = harness.view.read(cx).dock.as_ref().unwrap();
        let area = dock.area.clone();
        let layout = DockLayout::h_split()
            .child(
                DockLayout::tabs().panel_view(panel_handle(dock.part_tree.clone()), cx),
                Some(px(100.)),
            )
            .child(
                DockLayout::tabs().panel_view(dock.viewport_panel(), cx),
                None,
            );
        area.update(cx, |area, cx| area.set_center(layout, window, cx));
    })?;
    save(&harness.capture()?, directory, "dock-narrow.png")?;
    harness.cx.update_window(harness.window, |_, window, cx| {
        window.click("panel-header-tools", cx)
    })?;
    save(&harness.capture()?, directory, "dock-narrow-tools.png")?;
    harness
        .cx
        .update_window(harness.window, |_, window, cx| window.press("escape", cx))?;
    harness.cx.update_window(harness.window, |_, window, cx| {
        let dock = harness.view.read(cx).dock.as_ref().unwrap();
        let area = dock.area.clone();
        let layout = DockLayout::tabs()
            .panel_view(dock.viewport_panel(), cx)
            .panel_view(panel_handle(dock.part_tree.clone()), cx);
        area.update(cx, |area, cx| area.set_center(layout, window, cx));
    })?;
    save(&harness.capture()?, directory, "dock-canvas-group.png")?;
    i18n::activate(Some("zh-CN"));
    harness
        .cx
        .update(|cx| theme::change(gpui_kit::component::ThemeMode::Light, cx));
    harness.view.update(&mut harness.cx, |_, cx| cx.notify());
    save(
        &harness.capture()?,
        directory,
        "dock-canvas-group-zh-light.png",
    )?;
    i18n::activate(Some("en"));
    Ok(())
}

pub(crate) fn workspace_layout_screenshots(directory: &std::path::Path) -> anyhow::Result<()> {
    use zipzi_editor_core::{CommandId, Document, ObjectKind, PanelKind};

    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/local");
    for (name, apply, path) in [
        (
            "live2d",
            CommandId::ApplyLive2dLayout,
            assets.join("mao/runtime/mao_pro.model3.json"),
        ),
        (
            "spine",
            CommandId::ApplySpineLayout,
            assets.join("spine-evaluation/two-bone-ik/weixi_4.skel"),
        ),
    ] {
        for (width, height) in [(1440., 900.), (1100., 740.)] {
            let (document, _) = if apply == CommandId::ApplyLive2dLayout {
                Document::import_model3(&path)?
            } else {
                Document::import_spine(&path)?
            };
            let mut harness = Harness::with_size(width, height)?;
            harness.cx.update_window(harness.window, |_, window, cx| {
                harness.view.update(cx, |view, cx| -> anyhow::Result<()> {
                    view.replace_editor(Editor::from_document(document), cx);
                    view.refresh_document(window, cx);
                    view.run_command(apply, window, cx);
                    let document = view.editor.document().unwrap();
                    let kind = if apply == CommandId::ApplyLive2dLayout {
                        ObjectKind::Mesh
                    } else {
                        ObjectKind::RigConstraint
                    };
                    if let Some(object) = document
                        .object_index()
                        .objects
                        .iter()
                        .find(|object| object.reference.kind == kind)
                    {
                        view.editor.inspect_authoring_object(
                            view.editor.active_id().unwrap(),
                            object.reference.clone(),
                        )?;
                    }
                    view.redraw(cx);
                    Ok(())
                })
            })??;
            harness.capture()?;
            harness.cx.update_window(harness.window, |_, window, cx| {
                harness.view.update(cx, |view, cx| {
                    view.run_command(CommandId::FitView, window, cx)
                });
            })?;
            save(
                &harness.capture()?,
                directory,
                &format!("workspace-{name}-modeling-{width}x{height}.png"),
            )?;

            harness.cx.update_window(harness.window, |_, window, cx| {
                harness.view.update(cx, |view, cx| -> anyhow::Result<()> {
                    view.run_command(CommandId::AnimationWorkspace, window, cx);
                    let id = view.editor.active_id().unwrap();
                    if let Some(motion) = view.editor.document().unwrap().motion_resources().first()
                    {
                        view.editor.select_motion(id, motion.selection.clone())?;
                    }
                    view.redraw(cx);
                    Ok(())
                })
            })??;
            harness.capture()?;
            harness.cx.update_window(harness.window, |_, window, cx| {
                harness.view.update(cx, |view, cx| {
                    view.run_command(CommandId::FitView, window, cx)
                });
                window.render_frame(cx);
                let view = harness.view.read(cx);
                let dock = view.dock.as_ref().unwrap();
                let canvas = window.find("canvas-body").bounds();
                let timeline = window.find("function-editor").bounds();
                let motions = window.find("AnimationMotions").bounds();
                anyhow::ensure!(
                    canvas.bottom() <= timeline.top()
                        && motions.right() <= timeline.left()
                        && (motions.top() - timeline.top()).abs() < px(12.),
                    "Canvas {canvas:?}, Timeline {timeline:?}, Motions {motions:?}",
                );
                anyhow::ensure!(
                    dock.displayed(PanelKind::Properties, cx)
                        && dock.displayed(PanelKind::AnimationMotions, cx)
                );
                anyhow::ensure!(
                    (motions.size.width - px(width * 0.16)).abs() < px(12.),
                    "Motions width {:?} at window width {width}",
                    motions.size.width,
                );
                let collapse = window.find("dock-toggle-Bottom").bounds();
                anyhow::ensure!((timeline.right() - collapse.right()).abs() < px(12.));
                if apply == CommandId::ApplyLive2dLayout {
                    let deformer = window.find("deformer-tree-panel").bounds();
                    let parameters = window.find("parameters-panel").bounds();
                    anyhow::ensure!(
                        deformer.bottom() <= parameters.top()
                            && deformer.left() == parameters.left()
                            && deformer.right() == parameters.right()
                            && parameters.right() <= canvas.left(),
                        "Deformer Tree {deformer:?}, Parameters {parameters:?}, canvas {canvas:?}"
                    );
                } else {
                    anyhow::ensure!(dock.displayed(PanelKind::BoneTree, cx));
                }
                Ok::<_, anyhow::Error>(())
            })??;
            save(
                &harness.capture()?,
                directory,
                &format!("workspace-{name}-animation-{width}x{height}.png"),
            )?;
        }
    }
    Ok(())
}
