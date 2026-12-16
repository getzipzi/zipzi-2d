//! The panel has one vertical camera. Function rows occupy its first span,
//! followed by the cached motion tracks, when the definition has a player.
//! Build only the visible grid cells and never clone the motion track table.
use super::*;
use crate::ui::keyframe_mark::KeyframeMark;
use gpui_kit::{
    base::StyledExt as _,
    component::{Icon, button::ButtonCustomVariant},
};
use zipzi_editor_core::EditTarget;

// Channel commands, keyed values and source navigation have different roles.
pub(super) fn action_button(button: Button, icon: IconName) -> Button {
    compact::button(button).ghost().icon(icon).flex_shrink_0()
}

pub(super) fn source_button(button: Button) -> Button {
    action_button(button, IconName::GitBranch)
        .label(t!("timeline.open_source"))
        .tooltip(t!("timeline.open_source_hint"))
}

/// Open a nested definition with the same affordances in all three views.
pub(super) fn source_controls(
    name: &str,
    label_id: String,
    button_id: String,
    ports: Option<AnyElement>,
    open: impl Fn(&mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> (AnyElement, Div) {
    let double_click = open.clone();
    let label = div()
        .id(SharedString::from(label_id))
        .test_support()
        .flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .cursor_pointer()
        .child(
            Icon::new(IconName::GitBranch)
                .small()
                .text_color(cx.theme().primary),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_semibold()
                .child(name.to_owned()),
        )
        .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
            if ev.click_count == 2 {
                double_click(w, cx);
            }
        });
    let actions = control_functions::grid_row(30.)
        .gap_1()
        .child(
            source_button(Button::new(SharedString::from(button_id)))
                .on_click(move |_, w, cx| open(w, cx)),
        )
        .children(ports);
    (label.into_any_element(), actions)
}

pub(super) fn value_button(button: Button, label: String, keyed: bool, cx: &App) -> Button {
    let ink = cx.theme().primary;
    compact::button(button)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(ink.opacity(0.12))
                .foreground(ink)
                .hover(ink.opacity(0.22))
                .active(ink.opacity(0.32)),
        )
        .icon(KeyframeMark::from(Some(keyed)).icon())
        .label(label)
        .flex_shrink_0()
}

pub(super) struct Channels {
    pub context: Option<AnyElement>,
    pub add: Option<AnyElement>,
    pub tools: Vec<AnyElement>,
    pub rows: Vec<AnyElement>,
    pub height: f32,
    filter: String,
    scale: f32,
    visible: std::ops::Range<f32>,
    width: Pixels,
    share: f32,
    curve_height: f32,
    border: Hsla,
    rail: Hsla,
}

impl Channels {
    pub fn new(panel: &FunctionEditor, cx: &App) -> Self {
        let start = panel.view.scroll as f32;
        Self {
            border: cx.theme().border,
            rail: cx.theme().foreground.opacity(0.025),
            context: None,
            add: None,
            tools: vec![],
            rows: vec![],
            height: 0.,
            filter: panel.view.search.trim().to_lowercase(),
            scale: panel.ui_scale,
            visible: (start - panel.body_height).max(0.)..start + panel.body_height.max(300.),
            width: panel.item_column_width(),
            share: panel.item_column_max_share(),
            curve_height: if panel.view.mode == TimelineDisplayMode::Curves {
                if panel.numeric(cx) { 60. } else { 78. }
            } else if panel.numeric(cx) {
                36.
            } else {
                ROW
            },
        }
    }

    pub fn tool(&mut self, element: impl IntoElement) {
        self.tools.push(element.into_any_element());
    }

    fn matches(&self, label: &str) -> bool {
        self.filter.is_empty() || label.to_lowercase().contains(&self.filter)
    }

    fn reserve(&mut self, label: &str, height: f32) -> Option<f32> {
        if !self.matches(label) {
            return None;
        }
        let top = self.height;
        self.height += height * self.scale;
        (self.height >= self.visible.start && top < self.visible.end).then_some(top)
    }

    pub fn push(&mut self, label: &str, height: f32, element: impl IntoElement) {
        self.row(label, height, || element);
    }

    pub fn row<E: IntoElement>(&mut self, label: &str, height: f32, build: impl FnOnce() -> E) {
        let Some(top) = self.reserve(label, height) else {
            return;
        };
        self.rows.push(
            div()
                .absolute()
                .top(px(top))
                .h(px(height * self.scale))
                .w_full()
                .overflow_hidden()
                .child(build())
                .into_any_element(),
        );
    }

    /// Non-curve controls line up with the plot boundary. Extra input ports
    /// can scroll without taking the name or the open button out of reach.
    pub fn properties(
        &mut self,
        id: &str,
        label: &str,
        name: impl IntoElement,
        actions: impl IntoElement,
    ) {
        let (border, rail, width, share) = (self.border, self.rail, self.width, self.share);
        let scroll = SharedString::from(format!("function-properties-{id}"));
        self.row(label, 32., || {
            div()
                .flex()
                .items_center()
                .size_full()
                .border_b_1()
                .border_color(border)
                .child(
                    div()
                        .w(width)
                        .max_w(relative(share))
                        .h_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .overflow_hidden()
                        .px_2()
                        .gap_2()
                        .bg(rail)
                        .border_r_1()
                        .border_color(border)
                        .child(name),
                )
                .child(
                    div()
                        .id(scroll)
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .overflow_x_scroll()
                        .child(actions),
                )
        });
    }

    pub fn track(
        &mut self,
        label: &str,
        controls: impl IntoElement,
        plot: impl FnOnce() -> AnyElement,
    ) {
        let width = self.width;
        let share = self.share;
        let (border, rail) = (self.border, self.rail);
        self.row(label, self.curve_height, || {
            div()
                .size_full()
                .border_b_1()
                .border_color(border)
                .flex()
                .items_center()
                .child(
                    div()
                        .h_full()
                        .bg(rail)
                        .border_r_1()
                        .border_color(border)
                        .w(width)
                        .max_w(relative(share))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .child(controls),
                )
                .child(plot())
        });
    }
}

impl FunctionEditor {
    pub(super) fn numeric(&self, cx: &App) -> bool {
        self.owner.upgrade().is_some_and(|h| {
            matches!(
                h.read(cx).editor.edit_target(),
                EditTarget::Character | EditTarget::Definition
            )
        })
    }
    pub(super) fn input_range(&self, left: f64, span: f64, cx: &App) -> (f64, f64) {
        if self.numeric(cx)
            && let Some(axis) = &self.axis
        {
            return axis.visible_range(left, span);
        }
        let left = left.max(0.);
        (left, left + span)
    }
}
