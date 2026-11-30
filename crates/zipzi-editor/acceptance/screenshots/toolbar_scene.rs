//! Focused visual review of the main toolbar with a selected Warp at each UI scale.
use super::super::harness::Harness;
use super::common::save;
use crate::{
    settings::{Settings, UiScale},
    theme::{self, ColorTheme},
};
use gpui_kit::{BorrowAppContext as _, test::TestWindowExt};
use zipzi_core::{Canvas, Part, Transform, TransformData, Vec2, WarpTransform};
use zipzi_editor_core::{CommandId, Document, Editor, EditorCommand, ObjectKind, ObjectRef};

pub(super) fn toolbar_document() -> anyhow::Result<(Document, tempfile::TempDir)> {
    let assets = tempfile::tempdir()?;
    let mut session = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        Canvas::new(256., 256., Vec2::default(), 1.),
    )?;
    crate::test_fixture::publish_fixture(&mut session, "Toolbar fixture", |edit| {
        crate::test_fixture::insert_fixture_part(
            edit,
            Part {
                id: uuid::Uuid::from_u128(501).to_string(),
                name: "Part".into(),
                ..Default::default()
            },
        )?;
        crate::test_fixture::insert_transform(
            edit,
            Transform {
                id: uuid::Uuid::from_u128(502).to_string(),
                name: "Warp".into(),
                data: TransformData::Warp(WarpTransform {
                    bezier: None,
                    rows: 1,
                    columns: 1,
                    quad: false,
                    points: vec![
                        Vec2::new(32., 32.),
                        Vec2::new(224., 32.),
                        Vec2::new(32., 224.),
                        Vec2::new(224., 224.),
                    ],
                }),
                ..Default::default()
            },
        )
    })?;
    let saved = crate::test_fixture::save_fixture(&mut session, &assets.path().join("toolbar"))?;
    Ok((Document::open(&saved.path)?, assets))
}

pub(crate) fn run(directory: &std::path::Path) -> anyhow::Result<()> {
    for (mode, appearance) in [(ColorTheme::Dark, "dark"), (ColorTheme::Light, "light")] {
        let mut harness = Harness::with_size(1200., 820.)?;
        let (document, assets) = toolbar_document()?;
        harness.cx.update_window(harness.window, |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.replace_editor(Editor::from_document(document), cx);
                view.editor
                    .execute(EditorCommand::SelectObject(ObjectRef::new(
                        ObjectKind::Deformer,
                        uuid::Uuid::from_u128(502).to_string(),
                    )))
                    .unwrap();
                view.refresh_document(window, cx);
            });
        })?;
        harness.capture()?;
        harness.cx.update_window(harness.window, |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.run_command(CommandId::FitView, window, cx);
            });
        })?;
        for scale in UiScale::ALL {
            harness.cx.update(|cx| {
                cx.update_global::<Settings, _>(|settings, _| {
                    settings.set_ui_scale(scale).unwrap()
                });
                theme::change(mode, cx);
            });
            harness.view.update(&mut harness.cx, |_, cx| cx.notify());
            let frame = harness.capture()?;
            let (viewport, toolbar_height, device_scale) =
                harness.cx.update_window(harness.window, |_, window, cx| {
                    window.render_frame(cx);
                    let viewport = window.find("canvas-body").bounds();
                    let main = window.find("canvas-toolbar").bounds();
                    assert!((main.left() - viewport.left()).abs().as_f32() < 0.5);
                    assert!(window.try_find("deformer-actions").is_none());
                    let bone_chain = window.within("canvas-toolbar").find("draw-bone-chain");
                    assert!(bone_chain.visible());
                    (
                        viewport,
                        (main.bottom() - viewport.top()).as_f32(),
                        window.scale_factor(),
                    )
                })?;
            let crop = image::imageops::crop_imm(
                &frame,
                (viewport.left().as_f32() * device_scale).round() as u32,
                (viewport.top().as_f32() * device_scale).round() as u32,
                (viewport.size.width.as_f32() * device_scale).floor() as u32,
                (viewport
                    .size
                    .height
                    .as_f32()
                    .min(180_f32.max(toolbar_height + 8.))
                    * device_scale)
                    .floor() as u32,
            )
            .to_image();
            save(
                &crop,
                directory,
                &format!(
                    "toolbar-{appearance}-{}.png",
                    scale.label().trim_end_matches('%')
                ),
            )?;
        }
        harness.cx.update_window(harness.window, |_, _, cx| {
            cx.update_global::<Settings, _>(|settings, _| {
                settings.set_ui_scale(UiScale::Standard).unwrap()
            });
            harness.view.update(cx, |view, cx| {
                view.editor
                    .execute(EditorCommand::SelectObject(ObjectRef::new(
                        ObjectKind::Part,
                        uuid::Uuid::from_u128(501).to_string(),
                    )))
                    .unwrap();
                view.redraw(cx);
            });
        })?;
        harness.wait_for_frame()?;
        harness.cx.update_window(harness.window, |_, window, cx| {
            window.within("canvas-toolbar").click("draw-bone-chain", cx);
            let editor = &harness.view.read(cx).editor;
            assert!(editor.bone_chain_active_for(editor.primary_viewport_binding().unwrap()));
        })?;
        let frame = harness.capture()?;
        let toolbar = harness.element_image(&frame, "canvas-toolbar")?;
        save(
            &toolbar,
            directory,
            &format!("toolbar-bone-chain-active-{appearance}.png"),
        )?;
        save(
            &harness.element_image(&frame, "create-bones-title")?,
            directory,
            &format!("toolbar-create-bones-title-{appearance}.png"),
        )?;
        drop(assets);
    }
    Ok(())
}
