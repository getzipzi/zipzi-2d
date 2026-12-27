//! Native joint, rotation and scale events in a displayed Warp.
use super::super::harness::Harness;
use super::{common::save, warp_authoring_scene::fixture};
use gpui_kit::{
    InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point,
    px, test::TestWindowExt,
};
use zipzi_editor_core::{Editor, EditorCommand, SceneObjectType, ViewportPoint};

fn pointer(h: &mut Harness, p: ViewportPoint, phase: &str) -> anyhow::Result<()> {
    pointer_with_modifiers(h, p, phase, Modifiers::default())
}

fn pointer_with_modifiers(
    h: &mut Harness,
    p: ViewportPoint,
    phase: &str,
    modifiers: Modifiers,
) -> anyhow::Result<()> {
    h.cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        let position = window.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
        let event = match phase {
            "down" => MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            "up" => MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
            }
            .to_platform_input(),
            _ => MouseMoveEvent {
                position,
                modifiers,
                pressed_button: (phase == "drag").then_some(MouseButton::Left),
            }
            .to_platform_input(),
        };
        window.dispatch_event(event, cx);
        window.render_frame(cx);
    })?;
    Ok(())
}

pub(super) fn run(directory: &std::path::Path) -> anyhow::Result<()> {
    for locale in ["en", "zh-CN", "ja"] {
        let (mut document, _assets, warp) = fixture(zipzi_core::WarpBezierEditMode::Local)?;
        let plan = document.plan_scene_object_creation_in(
            zipzi_editor_core::PaletteProjection::Deformation,
            SceneObjectType::Bone,
            "Pivot".into(),
            &[warp],
        )?;
        let object = document
            .execute_scene_object_creation(&plan)?
            .suggested_selection[0]
            .clone();
        let mut h = Harness::new()?;
        crate::i18n::activate(Some(locale));
        h.cx.update_window(h.window, |_, window, cx| {
            window.activate_window();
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
                view.editor.reset_view();
                view.editor.pan_by(ViewportPoint { x: -128., y: 128. });
                view.refresh_document(window, cx);
            });
        })?;
        h.capture()?;
        h.cx.update_window(h.window, |_, _, cx| {
            h.view.update(cx, |view, cx| {
                view.editor.set_zoom_at(1., None);
                view.redraw(cx);
            });
        })?;
        save(
            &h.capture()?,
            directory,
            &format!("bone-under-warp-{locale}.png"),
        )?;
        let root = h.view.read_with(&h.cx, |v, _| {
            let overlay = v.editor.overlay();
            let bone = overlay.bones.iter().find(|bone| bone.selected).unwrap();
            assert!(
                v.editor
                    .document()
                    .unwrap()
                    .skeletal_document()
                    .bone(&object.id)
                    .unwrap()
                    .parent_id
                    .as_ref()
                    .unwrap()
                    .warp_id()
                    .is_some()
            );
            assert!(overlay.bone_ring.is_some());
            bone.origin
        });
        let radial = |angle: f32| {
            let (s, c) = angle.to_radians().sin_cos();
            ViewportPoint {
                x: root.x + 23. * c,
                y: root.y - 23. * s,
            }
        };
        pointer(&mut h, radial(0.), "down")?;
        for angle in [18., 45.] {
            pointer(&mut h, radial(angle), "drag")?;
            save(
                &h.capture()?,
                directory,
                &format!("bone-angle-{angle}-{locale}.png"),
            )?;
            h.view.read_with(&h.cx, |v, _| {
                let editor = &v.editor;
                assert!(editor.document().unwrap().has_pending_edit());
                let pose = editor.canvas_pose_properties(&object).unwrap().unwrap();
                let value = pose[&zipzi_editor_core::property::bone::ROTATION.key]
                    .number()
                    .unwrap();
                assert!((value - f64::from(angle)).abs() < 0.001);
            });
        }
        pointer(&mut h, radial(45.), "up")?;
        h.capture()?;
        let grip = h.view.read_with(&h.cx, |v, _| {
            let overlay = v.editor.overlay();
            let (a, b) = overlay.bone_scale_edges.unwrap()[0];
            ViewportPoint {
                x: (a.x + b.x) / 2.,
                y: (a.y + b.y) / 2.,
            }
        });
        let scaled = ViewportPoint {
            x: root.x + (grip.x - root.x) * 1.2,
            y: root.y + (grip.y - root.y) * 1.2,
        };
        pointer(&mut h, grip, "down")?;
        pointer(&mut h, scaled, "drag")?;
        pointer(&mut h, scaled, "up")?;
        save(
            &h.capture()?,
            directory,
            &format!("bone-scale-{locale}.png"),
        )?;
        h.view.read_with(&h.cx, |v, _| {
            let doc = v.editor.document().unwrap();
            let model = doc.skeletal_document();
            let b = model.bone(&object.id).unwrap();
            assert_eq!(b.length, 128.);
            assert!((b.setup.rotation - 45.).abs() < 0.001);
            assert!(b.setup.scale_x > 1.);
            assert_eq!(b.setup.scale_y, 1.);
            assert_eq!(doc.history_lengths(), (3, 0));
            assert!(v.feedback.error.is_none());
        });
    }
    Ok(())
}
