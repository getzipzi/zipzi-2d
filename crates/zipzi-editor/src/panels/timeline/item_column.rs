//! The item column's presentation-only divider and resize preview.
use super::*;
use crate::docking::LayoutPreset;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};

const MIN_WIDTH: f32 = 96.;
const DEFAULT_MAX_SHARE: f32 = 0.42;
const RESIZED_MAX_SHARE: f32 = 0.65;

#[derive(Default)]
pub(super) struct ItemColumn {
    pub(super) bounds: Rc<Cell<Bounds<Pixels>>>,
    preset: LayoutPreset,
    preferred_width: Option<f32>,
}

pub(crate) struct ItemColumnResized;

impl EventEmitter<ItemColumnResized> for FunctionEditor {}

pub(super) struct ColumnDrag {
    origin: Pixels,
    initial_width: Pixels,
    width: Pixels,
}

impl FunctionEditor {
    pub(super) fn item_column_width(&self) -> Pixels {
        match &self.interaction {
            Some(TimelineInteraction::Divider(drag)) => drag.width,
            _ => {
                let width = self
                    .item_column
                    .preferred_width
                    .unwrap_or_else(|| self.item_column.preset.timeline_item_width(self.compact));
                px(width * self.ui_scale)
            }
        }
    }

    pub(super) fn item_column_max_share(&self) -> f32 {
        if self.item_column_resizing() || self.item_column.preferred_width.is_some() {
            RESIZED_MAX_SHARE
        } else {
            DEFAULT_MAX_SHARE
        }
    }

    pub(super) fn item_column_resizing(&self) -> bool {
        matches!(self.interaction, Some(TimelineInteraction::Divider(_)))
    }

    pub(crate) fn saved_item_column_width(&self) -> Option<f32> {
        self.item_column.preferred_width
    }

    pub(crate) fn restore_item_column_layout(
        &mut self,
        preset: LayoutPreset,
        width: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        self.cancel_item_divider(cx);
        self.item_column.preset = preset;
        self.item_column.preferred_width = width.filter(|width| width.is_finite() && *width > 0.);
        cx.notify();
    }

    pub(super) fn item_column_divider(&self, cx: &mut Context<Self>) -> impl IntoElement {
        resize_handle::<(), Empty>("timeline-item-divider", Axis::Horizontal)
            .inside(HandleEdge::Trailing)
            .aria_label(t!("timeline.resize_items").into_owned())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if !this.allowed(window, cx) || this.interaction.is_some() {
                        return;
                    }
                    let width = this.item_column.bounds.get().size.width;
                    if width <= px(0.) {
                        return;
                    }
                    window.focus(&this.focus, cx);
                    this.interaction = Some(TimelineInteraction::Divider(ColumnDrag {
                        origin: event.position.x,
                        initial_width: width,
                        width,
                    }));
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
    }

    pub(super) fn move_item_divider(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.item_column_resizing() {
            return false;
        }
        if event.pressed_button == Some(MouseButton::Left) && self.allowed(window, cx) {
            self.sample_item_divider(event.position.x, cx);
        } else {
            self.cancel_item_divider(cx);
        }
        cx.stop_propagation();
        true
    }

    pub(super) fn release_item_divider(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.item_column_resizing() || event.button != MouseButton::Left {
            return false;
        }
        if self.allowed(window, cx) {
            self.sample_item_divider(event.position.x, cx);
            let Some(TimelineInteraction::Divider(drag)) = self.interaction.take() else {
                unreachable!("checked divider capture");
            };
            if drag.width != drag.initial_width {
                self.item_column.preferred_width = Some(f32::from(drag.width) / self.ui_scale);
                cx.emit(ItemColumnResized);
            }
            cx.notify();
        } else {
            self.cancel_item_divider(cx);
        }
        true
    }

    pub(super) fn cancel_item_divider(&mut self, cx: &mut Context<Self>) -> bool {
        let canceled = self
            .interaction
            .take_if(|active| matches!(active, TimelineInteraction::Divider(_)))
            .is_some();
        if canceled {
            cx.notify();
        }
        canceled
    }

    fn sample_item_divider(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(TimelineInteraction::Divider(drag)) = &mut self.interaction else {
            return;
        };
        let total = self.item_column.bounds.get().size.width + self.graph.get().size.width;
        let max = total * RESIZED_MAX_SHARE;
        let min = px(MIN_WIDTH * self.ui_scale).min(max);
        let delta = x - drag.origin;
        let width = if delta == px(0.) {
            drag.initial_width
        } else {
            (drag.initial_width + delta).clamp(min, max)
        };
        if width != drag.width {
            drag.width = width;
            cx.notify();
        }
    }
}
