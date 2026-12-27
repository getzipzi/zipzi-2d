pub(crate) mod about;
pub(crate) mod agent;
pub(crate) mod animation_export;
pub(crate) mod bone_icon_picker;
mod branding;
pub(crate) mod color_picker;
pub(crate) mod compact;
pub(crate) mod export;
pub(crate) mod form_dialog;
pub(crate) mod keyframe_mark;
pub(crate) mod manual_mesh;
pub(crate) mod mesh_generation;
pub(crate) mod object_identity;
pub(crate) mod object_reference;
pub(crate) mod property_details;
mod settings_dialog;
pub(crate) mod slide_number_input;
pub(crate) mod welcome;

use super::*;
use gpui_kit::component::{ActiveTheme, WindowExt};

impl EditorView {
    pub fn has_focused_input(&self, window: &mut Window, cx: &mut App) -> bool {
        window.has_focused_input(cx)
    }

    fn canvas_modifiers_changed(
        &mut self,
        event: &gpui_kit::ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Modifier events follow keyboard focus, which may be on a sidebar while
        // the pointer remains over a canvas. The idle tool state is shared by the
        // modeling viewports, so any valid binding can synchronize its modifiers.
        if self.editor.viewport_interaction_active() || self.modal || window.has_active_dialog(cx) {
            return;
        }
        let Some(binding) = self.editor.primary_viewport_binding() else {
            return;
        };
        if self
            .editor
            .update_canvas_modifiers(
                binding,
                event.modifiers.shift,
                event.modifiers.alt,
                crate::settings::primary_modifier(event.modifiers),
            )
            .is_ok()
        {
            self.sync_viewport_notice(cx);
            workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
            self.notify_canvas(cx);
        }
    }
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = benchmark::parameter_overlay::ui_span("ui.editor_render");
        let modal = self.modal || window.has_active_dialog(cx);
        let theme = cx.theme();

        let workspace = self.dock.as_ref().map(|dock| {
            div()
                .flex_1()
                .min_h_0()
                .child(dock.area.clone())
                .into_any_element()
        });
        #[cfg(any(test, feature = "test-support"))]
        let workspace = if let Some(scene) = &self.presentation.viewport_scene {
            Some(
                div()
                    .id("viewport-test-scene")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .children(scene.panels.iter().enumerate().map(|(index, panel)| {
                        div()
                            .id(("viewport-test-panel", index))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(panel.clone())
                    }))
                    .into_any_element(),
            )
        } else {
            workspace
        };
        self.action_handlers(modal, cx)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_size(compact::rem(compact::BODY))
            .on_modifiers_changed(cx.listener(Self::canvas_modifiers_changed))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.route_key(event, window, cx)
            }))
            .capture_key_up(cx.listener(|this, event: &KeyUpEvent, window, cx| {
                this.release_bone_nudge(&event.keystroke.key, window, cx);
                this.release_draw_order_key(&event.keystroke.key, window, cx);
                this.input_router
                    .release_brush_size_key(&event.keystroke.key);
            }))
            .child(workspace::render_title_bar(self, modal, window, cx))
            .children(workspace)
            .child(self.feedback.bar.clone())
            .child(self.pointer_observer(window, cx))
            // Keep the file drop target above workspace hitboxes and the welcome dialog.
            .child(
                deferred(
                    div()
                        .absolute()
                        .inset_0()
                        .on_drop(cx.listener(Self::drop_files)),
                )
                .with_priority(gpui_kit::base::POPUP_PRIORITY),
            )
            .into_any_element()
    }
}
