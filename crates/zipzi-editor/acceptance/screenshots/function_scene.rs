//! Exercise the real renderer on an archived nested call and its source.
use super::{Harness, common::save};
use gpui_kit::test::TestWindowExt;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{
    AnimationPreviewMode, CommandId, Document, Editor, EditorCommand, TimelineChannelId,
};

pub(super) fn run(directory: &std::path::Path) -> anyhow::Result<()> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/calls/blink-v53.zipzi");
    let document = Document::open(&file)?;
    let eye_id = document.skeletal_document().parameter_order()[0].clone();
    let eye = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: eye_id.clone(),
    });
    let mut h = Harness::with_size(1440., 922.)?;
    crate::i18n::activate(Some("zh-CN"));
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            let editor = Editor::from_document(document);
            v.replace_editor(editor, cx);
            v.set_status_message(file.file_name().unwrap().to_string_lossy(), cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
    })?;
    save(&h.capture()?, directory, "Function-start.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("assets-filter", cx);
        w.render_frame(cx);
    })?;
    save(&h.capture()?, directory, "Assets-filter.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("assets-filter", cx);
        w.render_frame(cx);
        let index = h.view.read(cx).editor.document().unwrap().asset_index();
        let blink = index
            .rows
            .iter()
            .position(|row| row.name == "Blink")
            .unwrap();
        w.click(("workbench-asset", blink), cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.show_panel(zipzi_editor_core::PanelKind::Relations, w, cx)
        });
        w.render_frame(cx);
        assert!(w.find("relations-in").visible());
    })?;
    save(&h.capture()?, directory, "Assets-Blink.png")?;
    // The source-navigation scenario needs a fresh first visit to Blink.
    // Directly opening it above already initialized its tab's snap setting.
    let fresh = Document::open(&file)?;
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.replace_editor(Editor::from_document(fresh), cx);
            v.refresh_document(w, cx);
            v.show_panel(zipzi_editor_core::PanelKind::Properties, w, cx);
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Motions, w, cx)
        });
        w.render_frame(cx);
    })?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("edit-setup", cx);
        w.render_frame(cx);
        w.find("function-start-hint");
    })?;
    save(&h.capture()?, directory, "Function-setup.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("edit-function", cx);
        w.render_frame(cx);
        w.click(("animation-motion", 1usize), cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor
                .set_animation_preview_mode(id, AnimationPreviewMode::Editing)
                .unwrap();
            v.run_command(CommandId::FitView, w, cx);
        });
    })?;
    let mut canvas = Vec::new();
    for frame in [30, 40, 48] {
        h.cx.update_window(h.window, |_, w, cx| {
            h.view.update(cx, |v, cx| {
                let id = v.editor.active_id().unwrap();
                v.editor.seek_timeline(id, frame as f32 / 30.).unwrap();
                assert_eq!(
                    v.editor.motion_field_value(&eye),
                    Some(if frame == 40 { 1. } else { 0. })
                );
                v.redraw(cx);
            });
            w.render_frame(cx);
            w.find("function-label-blink");
        })?;
        let shot = h.capture()?;
        h.cx.update_window(h.window, |_, _, cx| {
            let view = h.view.read(cx);
            assert_eq!(
                view.displayed_animation().unwrap().parameters[&eye_id],
                if frame == 40 { 1. } else { 0. }
            );
        })?;
        save(&shot, directory, &format!("Happy-{frame}.png"))?;
        canvas.push(h.canvas_image(&shot)?);
    }
    // Locale changes are process-wide. Exercise them in this isolated
    // screenshot process, not alongside other concurrent UI tests.
    for locale in ["en", "ja", "zh-CN"] {
        crate::i18n::activate(Some(locale));
        h.cx.update_window(h.window, |_, w, cx| {
            h.view.update(cx, |v, cx| v.redraw(cx));
            w.refresh();
            w.render_frame(cx);
        })?;
        let shot = h.capture()?;
        if locale != "zh-CN" {
            save(&shot, directory, &format!("Happy-48-{locale}.png"))?;
        }
        h.cx.update_window(h.window, |_, w, _| {
            let left = w.find("function-add").bounds();
            let play = w.find("animation-play-pause").bounds();
            assert!(left.right() <= play.left(), "{locale} {left:?} {play:?}");
        })?;
    }
    anyhow::ensure!(
        canvas[0] != canvas[1] && canvas[1] != canvas[2],
        "the two blinks must close and reopen the eyes"
    );
    h.cx.update_window(h.window, |_, w, cx| {
        let key = format!("function-marker-blink-{}", (48f32 / 30.).to_bits());
        w.click(key.clone(), cx);
        w.render_frame(cx);
        assert_eq!(w.find(key).selected(), Some(true));
    })?;
    save(&h.capture()?, directory, "Happy-selected.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.double_click("function-label-blink", cx);
        w.render_frame(cx);
        let e = &h.view.read(cx).editor;
        assert_eq!(e.current_function_name().as_deref(), Some("Blink"));
        assert_eq!(e.animation().unwrap().edit_time, 10. / 30.);
    })?;
    save(&h.capture()?, directory, "Blink-10.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        let tab = h
            .view
            .read(cx)
            .editor
            .function_tabs()
            .into_iter()
            .find(|tab| tab.name == "Happy")
            .unwrap();
        w.click(format!("function-tab-{}", tab.definition), cx);
        w.render_frame(cx);
        w.click("function-label-blink", cx);
        w.press("k", cx);
        w.render_frame(cx);
    })?;
    h.cx.run_until_parked();
    save(&h.capture()?, directory, "Happy-keyboard.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.input("5", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(h.view.read(cx).editor.motion_field_value(&eye), Some(0.5));
    })?;
    let half = h.capture()?;
    let middle = h.canvas_image(&half)?;
    anyhow::ensure!(
        middle != canvas[1] && middle != canvas[2],
        "K must affect the presented pose"
    );
    save(&half, directory, "Happy-48-half.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("timeline-flow", cx);
        w.render_frame(cx);
    })?;
    save(&h.capture()?, directory, "Happy-connections.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("flow-back", cx);
        w.render_frame(cx);
    })?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("timeline-view", cx);
        w.render_frame(cx);
    })?;
    save(&h.capture()?, directory, "Happy-curve.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        let clip = h
            .view
            .read(cx)
            .editor
            .animation()
            .unwrap()
            .motion
            .as_ref()
            .unwrap()
            .clip_id
            .clone();
        w.click("function-menu-blink", cx);
        w.render_frame(cx);
        w.within("popup-menu").hover(0usize, cx);
        w.render_frame(cx);
        w.click("function-interval-bezier", cx);
        w.render_frame(cx);
        assert!(w.try_find("function-submit").is_none());
        w.render_frame(cx);
        w.find(format!("function-handle-pace/{clip}-0"));
    })?;
    save(&h.capture()?, directory, "Happy-bezier.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
    })?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("timeline-view-overview", cx);
        w.render_frame(cx);
    })?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("function-sample-blink", cx);
        w.press("cmd-a", cx);
        w.render_frame(cx);
    })?;
    h.cx.run_until_parked();
    save(&h.capture()?, directory, "Happy-sample.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.input("3.25", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        w.double_click("function-label-blink", cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.animation().unwrap().edit_time, 3.25 / 30.);
        assert!(!editor.timeline_view().unwrap().snap);
    })?;
    save(&h.capture()?, directory, "Blink-3.25.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("function-context-toggle", cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(
            editor.parent_preview().unwrap().parent_values["time"],
            48. / 30.
        );
        assert_eq!(editor.animation().unwrap().edit_time, 3.25 / 30.);
    })?;
    h.wait_for_frame()?;
    save(&h.capture()?, directory, "Blink-parent.png")?;
    h.cx.update_window(h.window, |_, _, cx| {
        let shown = h.view.read(cx).displayed_animation().unwrap();
        assert!((shown.parameters[&eye_id] - 0.675).abs() < 0.00001);
    })?;
    h.cx.update_window(h.window, |_, w, cx| {
        let tab = h
            .view
            .read(cx)
            .editor
            .function_tabs()
            .into_iter()
            .find(|tab| tab.name == "Happy")
            .unwrap();
        w.click(format!("function-tab-{}", tab.definition), cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
    })?;
    h.wait_for_frame()?;
    h.cx.update_window(h.window, |_, _, cx| {
        h.view.update(cx, |v, cx| {
            assert_eq!(v.displayed_animation().unwrap().parameters[&eye_id], 0.5);
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert_eq!(v.editor.motion_field_value(&eye), Some(0.));
            v.redraw(cx);
        });
    })?;
    h.wait_for_frame()?;
    h.cx.update_window(h.window, |_, _, cx| {
        assert_eq!(
            h.view.read(cx).displayed_animation().unwrap().parameters[&eye_id],
            0.
        );
    })?;
    // A call that follows time has no curve of its own. The parent playhead
    // must still cross the entire row, including the text at its left edge.
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("function-menu-blink", cx);
        w.render_frame(cx);
        w.click("time-source-blink-0", cx);
        w.render_frame(cx);
        w.click("output-apply", cx);
        w.render_frame(cx);
    })?;
    let mut follow = |frame: u32| -> anyhow::Result<_> {
        h.cx.update_window(h.window, |_, _, cx| {
            h.view.update(cx, |v, cx| {
                let id = v.editor.active_id().unwrap();
                v.editor.seek_timeline(id, frame as f32 / 30.).unwrap();
                v.editor
                    .update_timeline_view(id, |s| s.time_range = (0., 2.))
                    .unwrap();
                v.redraw(cx);
            });
        })?;
        let shot = h.capture()?;
        save(&shot, directory, &format!("Happy-follow-{frame}.png"))?;
        h.element_image(&shot, "function-plot-blink")
    };
    let early = follow(3)?;
    let late = follow(45)?;
    assert_eq!(early.dimensions(), late.dimensions());
    for frame in [3, 45] {
        let x = early.width() * frame / 60;
        anyhow::ensure!(
            (x - 2..=x + 2).any(|col| (1..early.height() - 1)
                .all(|y| early.get_pixel(col, y) != late.get_pixel(col, y))),
            "Missing playhead on the follow-time row at frame {frame}"
        );
    }
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/controls/joy-v53.zipzi");
    let document = Document::open(&file)?;
    let joy = document.skeletal_document().parameter_order()[2].clone();
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            let editor = Editor::from_document(document);
            v.replace_editor(editor, cx);
            v.show_panel(zipzi_editor_core::PanelKind::Parameters, w, cx);
            v.set_status_message("joy-v53.zipzi", cx);
            v.run_command(CommandId::FitView, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{joy}"), cx);
        w.render_frame(cx);
        w.find("parameter-drivers");
    })?;
    let initial = h.capture()?;
    save(&initial, directory, "Joy-0.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("parameter-drivers", cx);
        w.render_frame(cx);
        w.find("control-key-apply-HappyFace");
    })?;
    save(&h.capture()?, directory, "Joy-drivers.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("parameter-drivers", cx);
        w.render_frame(cx);
    })?;
    let initial = h.canvas_image(&initial)?;
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            let mut input = v.editor.parameter_preview_input().unwrap();
            assert!(
                v.editor
                    .apply_parameter_preview_input(&mut input, vec![(joy, 1.)])
                    .unwrap()
            );
            v.complete_preview_edit(Ok(()), cx);
            let axis = v.editor.document().unwrap().parameter_timeline().unwrap();
            assert_eq!(axis.context.fixed[&eye_id], 0.6);
            v.redraw(cx);
        });
        w.render_frame(cx);
    })?;
    let smiling = h.capture()?;
    anyhow::ensure!(
        initial != h.canvas_image(&smiling)?,
        "Joy did not change the rendered character"
    );
    save(&smiling, directory, "Joy-1.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("timeline-flow", cx);
        w.render_frame(cx);
    })?;
    save(&h.capture()?, directory, "Joy-connections.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("flow-back", cx);
        w.render_frame(cx);
    })?;
    // A direct property and its ordinary shape share the same object group.
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/calls/face-v53.zipzi");
    let mut document = Document::open(&file)?;
    let model = document.skeletal_document();
    let axis = model.parameter_order()[0].clone();
    let mesh = model.mesh_order()[0].clone();
    document.set_preview_parameters(&[
        (axis.clone(), 15.),
        (model.parameter_order()[1].clone(), 15.),
    ])?;
    // The object, direct property and ordinary shape should share this display color.
    document.set_object_property(
        &zipzi_editor_core::ObjectRef::new(zipzi_editor_core::ObjectKind::Mesh, &mesh),
        zipzi_editor_core::property::display_color::PATH,
        serde_json::json!([245, 143, 180]),
    )?;
    let property = h.cx.update_window(h.window, |_, w, cx| {
        let property = h.view.update(cx, |v, cx| {
            v.replace_editor(Editor::from_document(document), cx);
            v.set_status_message("face-v53.zipzi", cx);
            let id = v.editor.active_id().unwrap();
            v.show_parameter_axis(id, &axis, w, cx);
            let view = v.editor.document().unwrap().parameter_timeline().unwrap();
            v.editor
                .add_parameter_property(
                    id,
                    view.source(),
                    &TimelineChannelId::Property(StateProperty::MeshAppearance {
                        mesh,
                        channel: zipzi_core::document::MeshAppearanceChannel::Opacity,
                    }),
                )
                .unwrap();
            v.run_command(CommandId::FitView, w, cx);
            v.redraw(cx);
            v.editor
                .document()
                .unwrap()
                .parameter_timeline()
                .unwrap()
                .properties[0]
                .application
                .clone()
        });
        w.render_frame(cx);
        property
    })?;
    save(&h.capture()?, directory, "Parameter-tree.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click(format!("timeline-solo-property-{property}"), cx);
        w.render_frame(cx);
        w.find("timeline-clip-compare");
    })?;
    save(&h.capture()?, directory, "Parameter-solo.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("timeline-clip-clear", cx);
        w.render_frame(cx);
        w.click("timeline-view-overview", cx);
        w.render_frame(cx);
    })?;
    save(&h.capture()?, directory, "Parameter-overview.png")?;
    // A normal parameter tab leaves coordinate controls in Parameters.
    let mut face = Document::open(&file)?;
    face.set_preview_parameters(&[
        (axis.clone(), -30.),
        (model.parameter_order()[1].clone(), 30.),
    ])?;
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.replace_editor(Editor::from_document(face), cx);
            v.show_panel(zipzi_editor_core::PanelKind::Parameters, w, cx);
            v.show_parameter_axis(v.editor.active_id().unwrap(), &axis, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert!(w.try_find("grid-remove-sample").is_none());
        assert!(w.try_find("grid-sampling").is_none());
    })?;
    save(&h.capture()?, directory, "Parameter-axis.png")?;
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/properties/happy-v53.zipzi");
    let document = Document::open(&file)?;
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.replace_editor(Editor::from_document(document), cx);
            v.set_status_message("happy-v53.zipzi", cx);
            v.show_panel(zipzi_editor_core::PanelKind::Assets, w, cx);
            v.dock
                .as_ref()
                .unwrap()
                .assets
                .update(cx, |p, cx| p.choose_section(None, w, cx));
            v.run_command(CommandId::FitView, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.find("assets-list");
    })?;
    save(&h.capture()?, directory, "Assets-tree.png")?;
    Ok(())
}
