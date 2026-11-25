//! Bone icon field and searchable palette, using the artwork shown on the canvas.
use super::compact;
use crate::t;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    popover::Popover,
};
use gpui_kit::{prelude::*, *};
use zipzi_editor_render::bone_icons;

type SelectIcon = Box<dyn Fn(&str, &mut Window, &mut App)>;

pub(crate) struct BoneIconPicker {
    selected: String,
    point_bone: bool,
    disabled: bool,
    open: bool,
    search: Entity<InputState>,
    on_select: SelectIcon,
    _search_events: Subscription,
}

impl BoneIconPicker {
    pub fn new(
        on_select: impl Fn(&str, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("skeletal.icon_search")));
        let events = cx.subscribe_in(
            &search,
            window,
            |this: &mut Self, _, event: &InputEvent, window, cx| {
                if !this.open || this.disabled {
                    return;
                }
                match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => this.choose_search_result(window, cx),
                    _ => {}
                }
            },
        );
        Self {
            selected: String::new(),
            point_bone: false,
            disabled: false,
            open: false,
            search,
            on_select: Box::new(on_select),
            _search_events: events,
        }
    }

    pub fn configure(
        &mut self,
        selected: &str,
        point_bone: bool,
        disabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.selected != selected || self.point_bone != point_bone || self.disabled != disabled {
            self.selected.clear();
            self.selected.push_str(selected);
            self.point_bone = point_bone;
            self.disabled = disabled;
            if disabled {
                self.open = false;
            }
            cx.notify();
        }
    }

    fn choose_search_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value();
        if !query.trim().is_empty()
            && let Some(first) = matching(&query).next()
        {
            self.choose(first, window, cx);
        }
    }

    fn choose(&mut self, name: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.open && !self.disabled {
            self.open = false;
            if self.selected != name {
                (self.on_select)(name, window, cx);
            }
            cx.notify();
        }
    }

    fn glyph(&self, name: &str) -> Icon {
        let default = if self.point_bone { "cross" } else { "bone" };
        let glyph = bone_icons::get(name)
            .or_else(|| bone_icons::get(default))
            .unwrap();
        Icon::default().data(glyph.svg())
    }

    fn option(&self, name: &'static str, cx: &Context<Self>) -> Button {
        let label: SharedString = if name.is_empty() {
            t!("skeletal.default_icon").into()
        } else {
            name.into()
        };
        let selected = self.selected == name;
        Button::new(SharedString::from(format!(
            "bone-icon-option-{}",
            if name.is_empty() { "auto" } else { name }
        )))
        .ghost()
        .xsmall()
        .selected(selected)
        .toggled(selected)
        .accessibility_label(label.clone())
        .tooltip(label.clone())
        .icon(self.glyph(name))
        .when(name.is_empty(), |button| {
            button.w_full().justify_start().label(label)
        })
        .on_click(cx.listener(move |this, _, window, cx| this.choose(name, window, cx)))
    }
}

fn matching(query: &str) -> impl Iterator<Item = &'static str> {
    let query = query.trim().to_ascii_lowercase();
    bone_icons::names().filter(move |name| name.to_ascii_lowercase().contains(&query))
}

impl Render for BoneIconPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label: SharedString = if self.selected.is_empty() {
            t!("skeletal.default_icon").into()
        } else {
            self.selected.clone().into()
        };
        let trigger = Button::new("property-select-icon")
            .ghost()
            .xsmall()
            .icon(self.glyph(&self.selected))
            .disabled(self.disabled)
            .accessibility_label(format!("{} · {label}", t!("skeletal.bone_icon")))
            .tooltip(label);
        let popup = Popover::new("bone-icon-picker")
            .p(compact::rem(4.))
            .trigger_style(StyleRefinement::default().w_5())
            .track_focus(&self.search.read(cx).focus_handle(cx))
            .open(self.open)
            .on_open_change(cx.listener(|this, open, window, cx| {
                this.open = *open && !this.disabled;
                if this.open {
                    this.search
                        .update(cx, |search, cx| search.set_value("", window, cx));
                }
                cx.notify();
            }))
            .trigger(trigger);
        if !self.open {
            return popup;
        }
        let query = self.search.read(cx).value();
        let names: Vec<_> = matching(&query).collect();
        let mut grid = div()
            .id("bone-icon-grid")
            .test_support()
            .overflow_y_scroll()
            .max_h(window.viewport_size().height * 0.5)
            .flex()
            .flex_col()
            .gap(compact::rem(2.));
        for row in names.chunks(7) {
            grid = grid.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .gap(compact::rem(2.))
                    .children(row.iter().map(|name| self.option(name, cx))),
            );
        }
        if names.is_empty() {
            grid = grid.child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("editor.tree_no_matches")),
            );
        }
        popup.child(
            div()
                .key_context("List")
                // Seven 20px XSmall buttons and six 2px gaps at the base UI scale.
                .w(compact::rem(152.))
                .flex()
                .flex_col()
                .gap(compact::rem(2.))
                .text_size(compact::rem(compact::BODY))
                .child(
                    div()
                        .on_action(cx.listener(
                            |picker, _: &gpui_kit::base::actions::Confirm, window, cx| {
                                if picker.search.update(cx, |input, cx| {
                                    input.marked_text_range(window, cx).is_some()
                                }) {
                                    cx.propagate();
                                } else {
                                    picker.choose_search_result(window, cx);
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .child(
                            compact::header_input(Input::new(&self.search))
                                .xsmall()
                                .id("bone-icon-search")
                                .aria_label(t!("skeletal.icon_search")),
                        ),
                )
                .when(query.trim().is_empty(), |panel| {
                    panel.child(self.option("", cx))
                })
                .child(grid),
        )
    }
}
