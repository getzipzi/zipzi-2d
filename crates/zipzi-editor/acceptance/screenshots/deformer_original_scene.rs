use super::super::harness::Harness;
use super::{common::save, properties_scene::show, warp_authoring_scene::fixture};
use gpui_kit::test::TestWindowExt;
use zipzi_editor_core::{
    DeformerAdjustment, Document, Editor, EditorCommand, ModelVector, ObjectKind, ObjectRef,
    ViewportPoint,
};

fn canvas_points(h: &Harness, object: &ObjectRef) -> Vec<zipzi_editor_core::ModelPoint> {
    h.view.read_with(&h.cx, |view, _| {
        view.modeling_frame()
            .unwrap()
            .canvas
            .geometry
            .controls
            .iter()
            .find(|c| c.object == *object)
            .unwrap()
            .points
            .clone()
    })
}
pub(super) fn run(directory: &std::path::Path) -> anyhow::Result<()> {
    for locale in ["en", "zh-CN", "ja"] {
        let mut h = Harness::new()?;
        crate::i18n::activate(Some(locale));
        let (document, _assets, object) = fixture(zipzi_core::WarpBezierEditMode::Local)?;
        h.cx.update_window(h.window, |_, window, cx| {
            h.view.update(cx, |view, cx| {
                let mut editor = Editor::from_document(document);
                editor
                    .set_workspace(zipzi_editor_core::LayoutTemplate::Modeling)
                    .unwrap();
                editor.enter_setup(editor.active_id().unwrap()).unwrap();
                view.replace_editor(editor, cx);
                view.editor
                    .execute(EditorCommand::SelectObject(object.clone()))
                    .unwrap();
                view.editor
                    .execute(EditorCommand::ToggleDeformerGrid)
                    .unwrap();
                view.editor.reset_view();
                view.editor.pan_by(ViewportPoint { x: -128., y: 128. });
                view.refresh_document(window, cx);
            })
        })?;
        h.capture()?;
        h.cx.update_window(h.window, |_, window, cx| {
            h.view.update(cx, |view, cx| {
                let target = view.editor.warp_transform_target(&object).unwrap();
                view.editor
                    .execute(EditorCommand::AdjustWarp {
                        target,
                        adjustment: DeformerAdjustment {
                            translation: ModelVector { x: 3., y: 0. },
                            angle: 10.,
                            scale: 0.8,
                        },
                    })
                    .unwrap();
                view.refresh_document(window, cx);
            })
        })?;
        h.capture()?;
        h.cx.update_window(h.window, |_, window, cx| {
            show(window, "property-original-update", cx);
            window.click("property-original-update", cx);
            window.render_frame(cx);
        })?;
        save(
            &h.capture()?,
            directory,
            &format!("deformer-original-warp-{locale}.png"),
        )?;
        let manual = canvas_points(&h, &object);
        h.cx.update_window(h.window, |_, window, cx| {
            for id in ["property-input-columns", "property-input-rows"] {
                show(window, id, cx);
                window.click(id, cx);
                window.press("cmd-a", cx);
                window.input("4", cx);
                window.press("enter", cx);
                window.render_frame(cx);
            }
        })?;
        h.capture()?;
        h.cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
        })?;
        h.capture()?;
        assert_eq!(canvas_points(&h, &object).len(), 25);
        h.cx.update_window(h.window, |_, window, cx| {
            show(window, "property-original-restore", cx);
            window.click("property-original-restore", cx);
            window.render_frame(cx);
        })?;
        save(
            &h.capture()?,
            directory,
            &format!("deformer-original-review-{locale}.png"),
        )?;
        h.cx.update_window(h.window, |_, window, cx| {
            window.click("original-restore-cancel", cx);
            window.render_frame(cx);
        })?;
        h.capture()?;
        assert_eq!(canvas_points(&h, &object).len(), 25);
        h.cx.update_window(h.window, |_, window, cx| {
            show(window, "property-original-restore", cx);
            window.click("property-original-restore", cx);
            window.render_frame(cx);
        })?;
        h.capture()?;
        h.cx.update_window(h.window, |_, window, cx| {
            window.click("original-restore-apply", cx);
            window.render_frame(cx);
        })?;
        let pixels = h.capture()?;
        let restored = canvas_points(&h, &object);
        assert_eq!(manual.len(), restored.len());
        for (a, b) in manual.iter().zip(&restored) {
            assert!((a.x - b.x).hypot(a.y - b.y) < 0.001);
        }
        h.view.read_with(&h.cx, |view, _| {
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
            assert_eq!(view.editor.document().unwrap().history_lengths(), (5, 0));
        });
        save(
            &pixels,
            directory,
            &format!("deformer-original-restored-{locale}.png"),
        )?;

        let (mut document, assets, _) = fixture(zipzi_core::WarpBezierEditMode::Local)?;
        let saved = document.save(&assets.path().join("bone-original"))?;
        drop(document);
        let mut sdk = crate::test_fixture::open_fixture(&saved.path)?;
        let bone = ObjectRef::new(ObjectKind::Bone, uuid::Uuid::from_u128(503).to_string());
        crate::test_fixture::publish_fixture(&mut sdk, "Bone original", |edit| {
            edit.create_bone(
                None,
                zipzi_core::skeleton::Bone {
                    id: bone.id.clone(),
                    name: "Bone".into(),
                    base_angle: 0.,
                    setup: zipzi_core::skeleton::BoneLocal {
                        x: 128.123456789,
                        y: 128.,
                        rotation: 20.,
                        scale_x: 0.8,
                        scale_y: 0.8,
                        ..Default::default()
                    },
                    inherit: zipzi_core::skeleton::Inherit::Direction,
                    part_visibility: true,
                    ..Default::default()
                },
            )
        })?;
        crate::test_fixture::save_fixture(&mut sdk, &saved.path)?;
        let document = Document::open(&saved.path)?;
        let mut h = Harness::new()?;
        crate::i18n::activate(Some(locale));
        h.cx.update_window(h.window, |_, window, cx| {
            h.view.update(cx, |view, cx| {
                let mut editor = Editor::from_document(document);
                editor
                    .set_workspace(zipzi_editor_core::LayoutTemplate::Modeling)
                    .unwrap();
                editor.enter_setup(editor.active_id().unwrap()).unwrap();
                view.replace_editor(editor, cx);
                view.editor
                    .execute(EditorCommand::SelectObject(bone.clone()))
                    .unwrap();
                view.refresh_document(window, cx);
            })
        })?;
        h.capture()?;
        h.cx.update_window(h.window, |_, window, cx| {
            show(window, "property-original-update", cx);
            window.click("property-original-update", cx);
            window.render_frame(cx);
        })?;
        save(
            &h.capture()?,
            directory,
            &format!("deformer-original-bone-{locale}.png"),
        )?;
    }
    Ok(())
}
