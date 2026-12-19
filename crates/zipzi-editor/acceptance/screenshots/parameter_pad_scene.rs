//! Compare linked and ordinary parameter tracks in the native renderer.
use super::super::{fixture, harness::Harness};
use super::common::save;
use crate::{
    settings::{Settings, UiScale},
    theme::{self, ColorTheme},
};
use gpui_kit::{BorrowAppContext as _, test::TestWindowExt};
use zipzi_editor_core::{
    Editor, EditorCommand, ObjectKind, ObjectRef, ParameterDraft, ParameterKeyformAction,
};

pub(crate) fn run(directory: &std::path::Path) -> anyhow::Result<()> {
    let mut harness = Harness::new()?;
    let (mut document, assets) = fixture::sample_document_with_scene_objects()?;
    document.select_object(ObjectRef::new(
        ObjectKind::Deformer,
        uuid::Uuid::from_u128(501).to_string(),
    ))?;
    let mut parameters = Vec::new();
    for axis in ["X", "Y", "Z"] {
        let id = document.create_parameter(ParameterDraft {
            name: format!("Angle_{axis}"),
            runtime_id: format!("ParamAngle{axis}"),
            minimum: -30.,
            maximum: 30.,
            default_value: 0.,
            ..Default::default()
        })?;
        document.edit_selected_parameter_keyforms(
            &id,
            ParameterKeyformAction::AddEndpointsAndMidpoint,
        )?;
        parameters.push(id);
    }
    // Select an indirectly driven mesh so the existing navigation button is
    // visible alongside both linked and ordinary tracks.
    let mesh = document
        .object_index()
        .parameter(&parameters[0])
        .indirect
        .iter()
        .find(|path| path.target.kind == ObjectKind::Mesh)
        .expect("ancestor binding influences a mesh")
        .target
        .clone();
    document.select_object(mesh.clone())?;
    document.toggle_parameter_link(&parameters[0])?;
    // Linked pads are a modeling control. Motion uses independent sliders.
    let mut editor = Editor::from_document(document);
    editor.enter_setup(editor.active_id().unwrap())?;
    harness._assets = assets;
    harness.cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.replace_editor(editor, cx);
            view.refresh_document(window, cx);
        });
    })?;
    for scale in UiScale::ALL {
        for (mode, appearance) in [(ColorTheme::Dark, "dark"), (ColorTheme::Light, "light")] {
            harness.cx.update(|cx| {
                cx.update_global::<Settings, _>(|settings, _| {
                    settings.set_ui_scale(scale).unwrap()
                });
                theme::change(mode, cx);
            });
            harness.view.update(&mut harness.cx, |_, cx| cx.notify());
            let frame = harness.capture()?;
            let crop = harness.cx.update_window(harness.window, |_, window, _| {
                let top = window
                    .find(format!("parameter-row-{}", parameters[0]))
                    .bounds();
                let bottom = window
                    .find(format!("parameter-row-{}", parameters[2]))
                    .bounds();
                let pad = window
                    .find(format!(
                        "parameter-pad-top-{}-{}",
                        parameters[0], parameters[1]
                    ))
                    .bounds();
                let ordinary = window
                    .within(format!("parameter-row-{}", parameters[2]))
                    .find("slider-bar-container")
                    .bounds();
                assert_eq!(pad.left(), ordinary.left(), "track left alignment");
                assert_eq!(pad.right(), ordinary.right(), "track right alignment");
                for parameter in &parameters {
                    let button = window.find(format!("parameter-indirect-{parameter}"));
                    assert!(
                        button.visible(),
                        "indirect influence navigation remains visible"
                    );
                }
                let device = window.scale_factor();
                (
                    (top.left().as_f32() * device).floor() as u32,
                    (top.top().as_f32() * device).floor() as u32,
                    (top.size.width.as_f32() * device).ceil() as u32,
                    ((bottom.bottom() - top.top()).as_f32() * device).ceil() as u32,
                )
            })?;
            let rows = image::imageops::crop_imm(&frame, crop.0, crop.1, crop.2, crop.3).to_image();
            save(
                &rows,
                directory,
                &format!(
                    "parameter-pad-{appearance}-{}.png",
                    scale.label().trim_end_matches('%')
                ),
            )?;
            // Follow the indirect link and check that the endpoint cursors
            // stay centered over the selected keys, even at pad corners.
            harness.cx.update_window(harness.window, |_, window, cx| {
                window.click(format!("parameter-indirect-{}", parameters[0]), cx);
            })?;
            let set_values = |view: &mut crate::EditorView, values: [f32; 3]| {
                view.editor
                    .execute(EditorCommand::SetPreviewParameters {
                        values: parameters.iter().cloned().zip(values).collect(),
                    })
                    .unwrap();
            };
            harness.view.update(&mut harness.cx, |view, cx| {
                set_values(view, [-30., 30., 30.]);
                view.redraw(cx);
            });
            let direct = harness.capture()?;
            harness.cx.update_window(harness.window, |_, window, _| {
                let [x, y, z] = parameters.as_slice() else {
                    unreachable!()
                };
                for (row, thumb, key) in [
                    (
                        x,
                        "parameter-pad-thumb",
                        format!("parameter-pad-key-{x}-{y}--30-30"),
                    ),
                    (z, "slider-thumb", format!("parameter-key-{z}-30")),
                ] {
                    let marker = window.find(key);
                    assert_eq!(marker.selected(), Some(true));
                    let bounds = window.find(format!("parameter-row-{row}")).bounds();
                    let hit = window
                        .within(format!("parameter-row-{row}"))
                        .find((thumb, 0_u32))
                        .bounds();
                    let dot = marker.bounds();
                    assert!(dot.left() >= bounds.left() && dot.right() <= bounds.right());
                    assert!(dot.top() >= bounds.top() && dot.bottom() <= bounds.bottom());
                    assert!((dot.center().x - hit.center().x).abs() <= gpui_kit::px(1.));
                    assert!((dot.center().y - hit.center().y).abs() <= gpui_kit::px(1.));
                }
            })?;
            let direct =
                image::imageops::crop_imm(&direct, crop.0, crop.1, crop.2, crop.3).to_image();
            save(
                &direct,
                directory,
                &format!(
                    "parameter-direct-{appearance}-{}.png",
                    scale.label().trim_end_matches('%')
                ),
            )?;
            harness.view.update(&mut harness.cx, |view, cx| {
                // Compare the ring on a pad key with the solid handle between slider keys.
                set_values(view, [0., 0., 15.]);
                view.editor
                    .execute(EditorCommand::SelectObjects(vec![]))
                    .unwrap();
                assert!(view.editor.workspace_selection().is_empty());
                view.redraw(cx);
            });
            let clear = harness.capture()?;
            harness.cx.update_window(harness.window, |_, window, _| {
                let [x, y, z] = parameters.as_slice() else {
                    unreachable!()
                };
                for key in [
                    format!("parameter-pad-key-{x}-{y}-0-0"),
                    format!("parameter-key-{z}-0"),
                ] {
                    assert_eq!(window.find(key).selected(), Some(false));
                }
                for id in &parameters {
                    assert!(
                        window
                            .try_find(format!("parameter-indirect-{id}"))
                            .is_none()
                    );
                }
            })?;
            let clear =
                image::imageops::crop_imm(&clear, crop.0, crop.1, crop.2, crop.3).to_image();
            save(
                &clear,
                directory,
                &format!(
                    "parameter-clear-{appearance}-{}.png",
                    scale.label().trim_end_matches('%')
                ),
            )?;
            harness.view.update(&mut harness.cx, |view, cx| {
                set_values(view, [0.; 3]);
                view.editor
                    .execute(EditorCommand::SelectObject(mesh.clone()))
                    .unwrap();
                view.redraw(cx);
            });
        }
    }
    Ok(())
}
