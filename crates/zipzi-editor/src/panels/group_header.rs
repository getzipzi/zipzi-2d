//! Shared folder and item rows for editor lists.
use crate::ui::compact;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{prelude::*, *};

pub const GROUP_ROW_HEIGHT: f32 = compact::ROW;
pub const ROW_LEFT_PADDING: f32 = 4.;
pub const GROUP_INDENT: f32 = 8.;

pub fn left_padding(depth: usize) -> Rems {
    compact::rem(ROW_LEFT_PADDING + depth.min(6) as f32 * GROUP_INDENT)
}

pub fn row_style<T: Styled>(element: T, depth: usize, cx: &App) -> T {
    element
        .rounded_none()
        .flex()
        .items_center()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .h(compact::rem(GROUP_ROW_HEIGHT))
        .pl(left_padding(depth))
        .pr_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted.opacity(if depth == 0 { 0.6 } else { 0.3 }))
}

pub fn item_style(
    element: Stateful<Div>,
    selected: bool,
    focused: bool,
    disabled: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    element
        .w_full()
        .min_w_0()
        .h(compact::rem(compact::ROW))
        .flex()
        .items_center()
        .gap(compact::rem(compact::GAP))
        .px(compact::rem(compact::PADDING))
        .rounded_none()
        .border_1()
        .border_color(if focused {
            theme.primary.opacity(0.6)
        } else {
            gpui::transparent_black()
        })
        .bg(if selected {
            theme.primary.opacity(0.15)
        } else {
            gpui::transparent_black()
        })
        .when(!disabled, |row| {
            row.cursor_pointer().hover(|style| {
                style.bg(if selected {
                    theme.primary.opacity(0.22)
                } else {
                    theme.muted
                })
            })
        })
        .when(disabled, |row| row.text_color(theme.muted_foreground))
}
