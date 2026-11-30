use super::compact;
use crate::{EditorView, settings::Settings, t};
use gpui_kit::component::{ActiveTheme, WindowExt, checkbox::Checkbox};
use gpui_kit::{prelude::*, *};

struct Preferences {
    error: Option<String>,
}

impl EditorView {
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preferences = cx.new(|_| Preferences { error: None });
        window.open_dialog(cx, move |dialog, window, cx| {
            dialog
                .title(t!("settings.title"))
                .w(compact::scaled(480., cx).min(window.viewport_size().width - px(24.)))
                .child(preferences.clone())
        });
    }
}

impl Render for Preferences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("editor-settings")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(compact::rem(compact::BODY))
            .child(
                div()
                    .id("settings-import")
                    .test_support()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("settings.import")),
            )
            .child(
                Checkbox::new("settings-merge-spine")
                    .label(t!("settings.merge_spine_slots").into_owned())
                    .checked(cx.global::<Settings>().import.spine_merge_single_mesh_slots)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        let settings = cx.global_mut::<Settings>();
                        let mut import = settings.import;
                        import.spine_merge_single_mesh_slots = *checked;
                        this.error = settings.set_import(import).err().map(|e| e.to_string());
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("settings.merge_spine_hint")),
            )
            .children(
                self.error
                    .as_ref()
                    .map(|error| div().text_color(cx.theme().danger).child(error.clone())),
            )
    }
}
