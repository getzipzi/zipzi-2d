//! SDK setup for users who installed the Editor without a source checkout.
use super::compact;
use crate::{sdk_info as sdk, t};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::{prelude::*, *};

pub(crate) fn show(window: &mut Window, cx: &mut App) {
    let copied = cx.new(|_| None::<&'static str>);
    let expanded = cx.new(|_| false);
    window.open_dialog(cx, move |dialog, _, cx| {
        let visible = *expanded.read(cx);
        let toggle = expanded.clone();
        let copy = |id: &'static str, label: String, text: String| {
            let state = copied.clone();
            compact::button(Button::new(id))
                .label(if *state.read(cx) == Some(id) {
                    t!("agent.copied").to_string()
                } else {
                    label
                })
                .on_click(move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    state.update(cx, |value, _| *value = Some(id));
                    window.refresh();
                })
        };
        let command = |id, title: String, value: &'static str| {
            div().flex().flex_col().gap_1().child(title).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_color(cx.theme().muted_foreground).child(value))
                    .child(copy(id, t!("agent.command").to_string(), value.into()).ghost()),
            )
        };
        let prompt = t!(
            "agent.prompt",
            editor = env!("CARGO_PKG_VERSION"),
            python = sdk::PYTHON,
            install = sdk::CONNECT
        );
        dialog
            .title(t!("agent.title"))
            .width(compact::scaled(580., cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .text_size(compact::rem(compact::BODY))
                    .child(t!("agent.intro"))
                    .child(
                        copy(
                            "agent-prompt",
                            t!("agent.copy").to_string(),
                            prompt.to_string(),
                        )
                        .primary()
                        .h(compact::rem(30.)),
                    )
                    .child(
                        div()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .pt_3()
                            .child(format!(
                                "Python SDK {}  ·  CPython {}",
                                sdk::VERSION,
                                sdk::PYTHON
                            )),
                    )
                    .child(command(
                        "agent-connect",
                        t!("agent.connected").to_string(),
                        sdk::CONNECT,
                    ))
                    .child(command(
                        "agent-local",
                        t!("agent.local").to_string(),
                        sdk::LOCAL,
                    ))
                    .child(
                        compact::button(Button::new("agent-guide"))
                            .ghost()
                            .label(if visible {
                                t!("agent.hide")
                            } else {
                                t!("agent.guide")
                            })
                            .on_click(move |_, window, cx| {
                                toggle.update(cx, |v, _| *v = !*v);
                                window.refresh();
                            }),
                    )
                    .when(visible, |panel| {
                        panel.child(
                            div()
                                .id("agent-docs")
                                .test_support()
                                .h(compact::rem(155.))
                                .overflow_y_scroll()
                                .child(sdk::guide()),
                        )
                    }),
            )
    });
}
