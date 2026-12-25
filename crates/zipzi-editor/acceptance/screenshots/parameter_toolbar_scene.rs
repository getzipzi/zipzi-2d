//! Review management and legend placement at every UI scale.
use super::super::{fixture, harness::Harness};
use super::common::save;
use crate::{
    settings::{Settings, UiScale},
    theme::{self, ColorTheme},
};
use gpui_kit::{BorrowAppContext as _, test::TestWindowExt};
use zipzi_editor_core::{Editor, ParameterDraft};

pub(crate) fn run(directory: &std::path::Path) -> anyhow::Result<()> {
    let mut harness = Harness::new()?;
    let (mut document, assets) = fixture::sample_document()?;
    let parameter = document.create_parameter(ParameterDraft {
        name: "Angle".into(),
        runtime_id: "Angle".into(),
        minimum: -1.,
        maximum: 1.,
        default_value: 0.,
        ..Default::default()
    })?;
    harness._assets = assets;
    harness.cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.replace_editor(Editor::from_document(document), cx);
            view.refresh_document(window, cx);
        });
    })?;
    harness.capture()?;
    harness.cx.update_window(harness.window, |_, window, cx| {
        window.click(format!("parameter-name-{parameter}"), cx);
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
                let standard = window.find("parameters-create").bounds();
                let right = window.find("parameter-legend-button").bounds().right();
                for id in ["parameters-reset-defaults"] {
                    let bounds = window.find(id).bounds();
                    assert_eq!(bounds.size, standard.size, "{id}: standard button size");
                    assert_eq!(
                        bounds.center().y,
                        standard.center().y,
                        "{id}: vertical alignment"
                    );
                }
                let device = window.scale_factor();
                (
                    (standard.left().as_f32() * device).floor() as u32,
                    (standard.top().as_f32() * device).floor() as u32,
                    ((right - standard.left()).as_f32() * device).ceil() as u32,
                    (standard.size.height.as_f32() * device).ceil() as u32,
                )
            })?;
            let toolbar =
                image::imageops::crop_imm(&frame, crop.0, crop.1, crop.2, crop.3).to_image();
            save(
                &toolbar,
                directory,
                &format!(
                    "parameter-toolbar-{appearance}-{}.png",
                    scale.label().trim_end_matches('%')
                ),
            )?;
        }
    }
    Ok(())
}
