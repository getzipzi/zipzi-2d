//! Edit the pinned projects through the real dock, render and reopen fresh copies.
use super::{Harness, common::save, properties_scene};
use gpui_kit::test::TestWindowExt;
use std::path::Path;
use zipzi_editor_core::{
    AnimationPreviewMode, CommandId, Document, Editor, EditorCommand, PanelKind,
};

fn open(h: &mut Harness, root: &Path, name: &str, layout: &str) -> anyhow::Result<Document> {
    let file = root.join(name);
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/function_v3")
            .join(name),
        &file,
    )?;
    let doc = Document::open(&file)?;
    let original = Document::open(&file)?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.replace_editor(Editor::from_document(doc), cx);
            v.refresh_document(w, cx);
        });
        w.render_frame(cx);
        crate::workspace::choose_layout(w, layout, cx);
        w.render_frame(cx);
        h.view
            .update(cx, |v, cx| v.run_command(CommandId::FitView, w, cx));
    })?;
    h.wait_for_frame()?;
    Ok(original)
}

fn reopen(h: &mut Harness, path: &Path) -> anyhow::Result<Document> {
    h.cx.update_window(h.window, |_, _, cx| {
        h.view.update(cx, |v, _| -> anyhow::Result<()> {
            let id = v.editor.active_id().unwrap();
            let mut completion = v.editor.prepare_save(id, path, false)?.run();
            v.editor.finish_save(&mut completion)?;
            v.editor.close_document(id, false)?;
            Ok(())
        })
    })??;
    Document::open(path)
}

pub(super) fn run(directory: &Path, layout: &str) -> anyhow::Result<()> {
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    let mut h = Harness::with_size(1520., 1060.)?;
    crate::i18n::activate(Some("zh-CN"));
    let original = open(&mut h, root, "hair-v53.zipzi", layout)?;
    let doc = original.skeletal_document();
    let add = doc.expression_order()[0].clone();
    let entry = doc.expression(&add).unwrap().entries[0].id.clone();
    let x = doc.parameter_order()[0].clone();
    let motion = doc.motion_order()[0].clone();
    h.cx.update_window(h.window, |_, w, cx| {
        if layout == "layout-modeling" {
            h.view.update(cx, |v, cx| {
                v.dock
                    .as_ref()
                    .unwrap()
                    .show(PanelKind::AnimationMotions, None, w, cx);
            });
            w.render_frame(cx);
        }
        w.click(("animation-motion", 0usize), cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor
                .set_animation_preview_mode(id, AnimationPreviewMode::Editing)
                .unwrap();
            v.editor.select_expression(id, add.clone()).unwrap();
            // Modeling may keep the motion list in front of the workbench.
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
    })?;
    let mesh = zipzi_editor_core::ObjectRef::new(
        zipzi_editor_core::ObjectKind::Mesh,
        &doc.mesh_order()[0],
    );
    let mut frames = Vec::new();
    for (step, expected) in [0.7_f32, 0.9, 0.7].into_iter().enumerate() {
        h.cx.update_window(h.window, |_, w, cx| {
            h.view.update(cx, |v, cx| {
                let id = v.editor.active_id().unwrap();
                v.editor
                    .set_animation_preview_mode(id, AnimationPreviewMode::Result)
                    .unwrap();
                v.editor.seek_timeline(id, 1.).unwrap();
                v.editor
                    .inspect_animation_resource(id, mesh.clone())
                    .unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
        })?;
        let image = h.capture()?;
        save(&image, directory, &format!("hair-{step}.png"))?;
        frames.push(h.canvas_image(&image)?);
        h.cx.update_window(h.window, |_, _, cx| {
            let actual = h.view.read(cx).displayed_animation().unwrap().parameters[&x];
            assert!((actual - expected).abs() < 1e-6, "{actual} vs {expected}");
        })?;
        if step == 0 {
            let (index, clock) = h.cx.update_window(h.window, |_, w, cx| {
                let rows = h
                    .view
                    .read(cx)
                    .editor
                    .function_contributions(&mesh)
                    .unwrap();
                let index = rows
                    .iter()
                    .position(|row| row.route.as_ref().is_some_and(|r| r.source.record == entry))
                    .unwrap();
                assert_eq!(rows[index].before, Some(0.5));
                w.click("trace-frame", cx);
                w.render_frame(cx);
                assert!(w.try_find("trace-stages").is_some());
                w.click("inspector-function-sources", cx);
                w.render_frame(cx);
                (index, h.view.read(cx).editor.animation().unwrap().time)
            })?;
            save(&h.capture()?, directory, "hair-sources.png")?;
            h.cx.update_window(h.window, |_, w, cx| {
                w.press("escape", cx);
                w.render_frame(cx);
            })?;
            save(&h.capture()?, directory, "hair-stages.png")?;
            h.cx.update_window(h.window, |_, w, cx| {
                w.click("timeline-flow", cx);
                w.render_frame(cx);
                assert!(w.try_find("flow-stages").is_some());
            })?;
            save(&h.capture()?, directory, "hair-connections.png")?;
            h.cx.update_window(h.window, |_, w, cx| {
                w.click("flow-back", cx);
                w.render_frame(cx);
            })?;
            h.cx.update_window(h.window, |_, w, cx| {
                w.click(format!("trace-stage-{index}"), cx);
                w.render_frame(cx);
                let e = &h.view.read(cx).editor;
                assert_eq!(e.animation().unwrap().time, clock);
                assert_eq!(e.expression_target(), Some(add.as_str()));
                assert_eq!(e.active_inspection().unwrap().object().unwrap().id, entry);
            })?;
            save(&h.capture()?, directory, "hair-source-row.png")?;
            h.cx.update_window(h.window, |_, w, cx| {
                w.click(format!("timeline-expression-value-{entry}"), cx);
                w.press("cmd-a", cx);
                w.input("0.4", cx);
                w.press("enter", cx);
            })?;
            h.wait_for_frame()?;
            h.cx.update_window(h.window, |_, w, cx| {
                w.click("function-source-return", cx);
                w.render_frame(cx);
                let e = &h.view.read(cx).editor;
                assert_eq!(e.edit_target(), zipzi_editor_core::EditTarget::Result);
                assert_eq!(e.animation().unwrap().time, clock);
                assert_eq!(e.active_inspection().unwrap().object(), Some(mesh.clone()));
            })?;
            h.wait_for_frame()?;
            h.cx.update_window(h.window, |_, w, cx| {
                w.render_frame(cx);
                assert!(w.try_find("trace-stale").is_some());
                let actual = h.view.read(cx).displayed_animation().unwrap().parameters[&x];
                assert!((actual - 0.9).abs() < 1e-6);
            })?;
            continue;
        }
        h.cx.update_window(h.window, |_, w, cx| {
            h.view.update(cx, |v, cx| {
                let id = v.editor.active_id().unwrap();
                v.editor
                    .set_animation_preview_mode(id, AnimationPreviewMode::Editing)
                    .unwrap();
                v.editor.seek_timeline(id, 0.).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
        })?;
        h.wait_for_frame()?;
        h.cx.update_window(h.window, |_, w, cx| {
            h.view.update(cx, |v, cx| {
                v.editor
                    .execute(if step == 1 {
                        EditorCommand::Undo
                    } else {
                        EditorCommand::Redo
                    })
                    .unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
        })?;
        h.wait_for_frame()?;
    }
    anyhow::ensure!(
        frames[0] != frames[1] && frames[0] == frames[2],
        "visible bend must change and undo"
    );
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.editor.enter_setup(v.editor.active_id().unwrap()).unwrap();
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::AnimationPhysics, None, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.within(("physics-group-row", 0usize))
            .click("physics-group-enabled", cx);
        w.render_frame(cx);
    })?;
    save(&h.capture()?, directory, "hair-physics.png")?;
    let reopened = reopen(&mut h, &root.join("edited.zipzi"))?;
    let model = reopened.skeletal_document();
    assert_eq!(model.motion(&motion), doc.motion(&motion));
    let mut expected = doc.expression(&add).unwrap().clone();
    expected.entries[0].value = 0.4;
    assert_eq!(model.expression(&add), Some(&expected));
    let mut physics = original.physics_definition().unwrap().as_ref().clone();
    std::sync::Arc::make_mut(&mut physics.data.settings[0]).enabled = false;
    assert_eq!(reopened.physics_definition().as_deref(), Some(&physics));

    let slider = open(&mut h, root, "slider-v53.zipzi", layout)?;
    let face = slider.skeletal_document().skeletal_constraint_order()[0].clone();
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.editor.enter_setup(v.editor.active_id().unwrap()).unwrap();
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Constraints, None, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click(format!("Constraints-{face}"), cx);
        w.render_frame(cx);
        properties_scene::show(w, "property-input-slider_time", cx);
        w.click("property-input-slider_time", cx);
        w.press("cmd-a", cx);
        w.input("0.25", cx);
        w.press("enter", cx);
        w.render_frame(cx);
    })?;
    save(&h.capture()?, directory, "slider.png")?;
    let reopened = reopen(&mut h, &root.join("retimed.zipzi"))?;
    let doc = reopened.skeletal_document();
    assert_eq!(
        doc.skeletal_constraint_order(),
        slider.skeletal_document().skeletal_constraint_order()
    );
    assert_eq!(
        doc.prepared_rig().unwrap().unwrap().setup_worlds()[2].origin[0],
        12.5
    );
    Ok(())
}
