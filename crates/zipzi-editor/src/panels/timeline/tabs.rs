use super::*;
use zipzi_editor_core::EditTarget;

impl Timeline {
    pub(super) fn function_tabs(&self, cx: &App) -> AnyElement {
        let Some(host) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let editor = &host.read(cx).editor;
        let Some(token) = editor.editing_context_token() else {
            return div().into_any_element();
        };
        let mut strip = div()
            .id("function-tabs")
            .test_support()
            .flex()
            .items_center()
            .w_full()
            .h(compact::rem(26.))
            .flex_shrink_0()
            .overflow_x_scroll()
            .gap_1()
            .px_1()
            .bg(cx.theme().background)
            .border_b_1()
            .border_color(cx.theme().border);
        for tab in editor.function_tabs() {
            let key = tab.definition;
            let owner = self.owner.clone();
            let activate = key.clone();
            let close = self.owner.clone();
            let label = if tab.valid {
                format!("ƒ  {}", tab.name)
            } else {
                format!("⚠  {}", tab.name)
            };
            strip = strip.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .when(tab.active, |d| {
                        d.border_b_2().border_color(cx.theme().primary)
                    })
                    .child(
                        compact::header_button(Button::new(SharedString::from(format!(
                            "function-tab-{key}"
                        ))))
                        .label(label)
                        .selected(tab.active)
                        .disabled(!tab.valid)
                        .on_click(move |_, w, cx| {
                            let _ = owner.update(cx, |o, cx| {
                                if !o.editor.editing_context_token_valid(token)
                                    || !o.prepare_property_inputs(token.document, w, cx)
                                {
                                    return;
                                }
                                let result =
                                    o.editor.activate_function_tab(token.document, &activate);
                                o.complete_edit(result, cx);
                            });
                        }),
                    )
                    .child(
                        compact::header_button(Button::new(SharedString::from(format!(
                            "function-close-{key}"
                        ))))
                        .label("×")
                        .on_click(move |_, w, cx| {
                            let _ = close.update(cx, |o, cx| {
                                if !o.editor.editing_context_token_valid(token)
                                    || !o.prepare_property_inputs(token.document, w, cx)
                                {
                                    return;
                                }
                                let result = o.editor.close_function_tab(token.document, &key);
                                o.complete_edit(result, cx);
                            });
                        }),
                    ),
            );
        }
        if editor.edit_target() == EditTarget::Motion
            && let Some(sample) = editor.function_sample_time()
            && editor.animation().is_some_and(|a| a.edit_time != sample)
        {
            let owner = self.owner.clone();
            strip = strip.child(
                compact::header_button(Button::new("function-return-sample"))
                    .label(t!("timeline.return_sample"))
                    .on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |o, cx| {
                            if !o.editor.editing_context_token_valid(token)
                                || !o.prepare_property_inputs(token.document, w, cx)
                            {
                                return;
                            }
                            let r = o.editor.seek_timeline(token.document, sample);
                            o.complete_edit(r, cx);
                        });
                    }),
            );
        }
        strip.into_any_element()
    }
}
