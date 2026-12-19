use super::super::toolbar::PanelToolbarPopover;
use super::track::{cursor_color, cursor_marker, key_marker_style, source_key_marker};
use crate::{
    t,
    ui::{compact, keyframe_mark::KeyframeMark},
};
use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt;
use gpui_kit::component::{ActiveTheme, Theme, button::Button};
use gpui_kit::{prelude::*, *};

#[derive(gpui_kit::IntoElement)]
pub(super) struct LegendButton {
    pub(super) motion: bool,
}

impl RenderOnce for LegendButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let viewport_height = window.viewport_size().height;
        let placement = window.use_keyed_state("parameter-legend-placement", cx, |_, _| {
            (Anchor::TopRight, viewport_height / 2.)
        });
        let (anchor, space) = *placement.read(cx);
        let label = t!("parameter.legend_title");
        div()
            .on_prepaint(move |bounds, window, cx| {
                let above = bounds.top();
                let below = window.viewport_size().height - bounds.bottom();
                // Keep the trigger outside the popover's hit region after viewport clamping.
                let next = if below >= above {
                    (Anchor::TopRight, below)
                } else {
                    (Anchor::BottomRight, above)
                };
                if next != *placement.read(cx) {
                    let placement = placement.clone();
                    let view = window.current_view();
                    window.defer(cx, move |_, cx| {
                        placement.update(cx, |current, _| *current = next);
                        cx.notify(view);
                    });
                }
            })
            .child(
                PanelToolbarPopover::new(
                    "parameter-legend-popover",
                    Button::new("parameter-legend-button")
                        .icon(IconName::CircleQuestionMark)
                        .accessibility_label(label.clone())
                        .tooltip(label),
                )
                .anchor(anchor)
                .content(move |_, window, cx| content(window, cx, space, self.motion)),
            )
    }
}

fn content(window: &Window, cx: &App, space: Pixels, motion: bool) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let color = cursor_color(false, true, theme);
    let cursor = div()
        .flex()
        .items_center()
        .gap(compact::rem(4.))
        .child(cursor_marker(color, false))
        .child(
            cursor_marker(color, true)
                .id("parameter-legend-cursor-ring")
                .test_support(),
        );

    div()
        .id("parameter-legend-content")
        .test_support()
        .w(compact::scaled(328., cx).min(window.viewport_size().width - px(32.)))
        .max_h(space - compact::scaled(32., cx))
        .overflow_y_scroll()
        .text_size(compact::rem(compact::BODY))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(compact::rem(3.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t!("parameter.legend_title")),
                )
                .child(entry(
                    key_marker_style(div(), true, theme),
                    t!("parameter.legend_key"),
                ))
                .child(entry(
                    key_marker_style(div(), false, theme),
                    t!("parameter.legend_other_targets"),
                ))
                .child(entry(
                    source_key_marker(div(), theme),
                    t!("parameter.legend_function_key"),
                ))
                .child(entry(cursor, t!("parameter.legend_current_value")))
                .when(motion, |legend| {
                    legend
                        .child(
                            heading(t!("parameter.legend_motion_keys"), theme)
                                .id("parameter-legend-motion-keys")
                                .test_support(),
                        )
                        .child(entry(
                            KeyframeMark::NoTrack.icon(),
                            t!("parameter.legend_motion_no_track"),
                        ))
                        .child(entry(
                            KeyframeMark::BetweenKeys.icon(),
                            t!("parameter.legend_motion_between_keys"),
                        ))
                        .child(entry(
                            KeyframeMark::AtPlayhead.icon(),
                            t!("parameter.legend_motion_at_playhead"),
                        ))
                }),
        )
}

fn heading(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .mt(compact::rem(5.))
        .text_color(theme.muted_foreground)
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

fn entry(sample: impl IntoElement, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_start()
        .gap(compact::rem(6.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .w(compact::rem(28.))
                .h(compact::rem(16.))
                .child(sample),
        )
        .child(div().flex_1().min_w_0().child(text.into()))
}
