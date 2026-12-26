//! Session-only display controls. Opening the popover is the first operation
//! that needs color input entities.
mod markers;
mod options;
use super::*;
use crate::ui::color_picker::{ColorField, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::{popover::Popover, toolbar::ToolbarGroup};
pub(super) use markers::PinDrag;
use zipzi_editor_core::{
    OnionAxis, OnionImage, OnionMarkers, OnionSampling, OnionSettings, OnionSkin,
};

#[derive(Clone)]
struct Controls {
    panel: WeakEntity<FunctionEditor>,
    document: DocumentId,
    fps: Option<f32>,
}

struct Stepper {
    label: SharedString,
    value: u16,
    text: String,
    limits: std::ops::RangeInclusive<u16>,
    step: u16,
}

impl Controls {
    fn change(&self, cx: &mut App, edit: impl FnOnce(&mut OnionSkin)) {
        let _ = self
            .panel
            .update(cx, |this, cx| this.change_onion(self.document, edit, cx));
    }

    fn new(panel: &FunctionEditor, document: DocumentId, cx: &Context<FunctionEditor>) -> Self {
        let fps = panel.axis.as_ref().and_then(|view| match view.axis.domain {
            zipzi_core::function::Domain::Seconds { fps, .. } => Some(fps),
            _ => None,
        });
        Self {
            panel: cx.weak_entity(),
            document,
            fps,
        }
    }

    fn coordinate(&self, position: f32) -> String {
        match self.fps {
            Some(fps) => axis::frame_label(position, fps),
            None => axis::number(position.into()),
        }
    }

    fn interval_text(&self, interval: u16) -> String {
        if self.fps.is_some() {
            format!("{interval} {}", t!("onion.frame_unit"))
        } else {
            format!("{interval}%")
        }
    }

    fn stepper(
        &self,
        id: &'static str,
        field: Stepper,
        set: impl Fn(&mut OnionSettings, u16) + Copy + 'static,
    ) -> Div {
        let Stepper {
            label,
            value,
            text,
            limits,
            step,
        } = field;
        let adjust = |name, icon, next| {
            let controls = self.clone();
            let hint = format!("{label}  {} {step}", if name == "down" { "−" } else { "+" });
            compact::header_button(Button::new(SharedString::from(format!("{id}-{name}"))))
                .icon(icon)
                .p_0()
                .disabled(value == next)
                .accessibility_label(hint.clone())
                .tooltip(hint)
                .on_click(move |_, _, cx| controls.change(cx, |s| set(&mut s.settings, next)))
        };
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(compact::rem(2.))
            .child(adjust(
                "down",
                IconName::Minus,
                value.saturating_sub(step).max(*limits.start()),
            ))
            .child(
                div()
                    .id(SharedString::from(format!("{id}-value")))
                    .test_support()
                    .w(compact::rem(54.))
                    .text_center()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(text),
            )
            .child(adjust(
                "up",
                IconName::Plus,
                value.saturating_add(step).min(*limits.end()),
            ))
    }

    fn interval_control(&self, id: &'static str, settings: OnionSettings) -> Div {
        let timed = self.fps.is_some();
        let value = settings.range(timed).interval;
        self.stepper(
            id,
            Stepper {
                label: t!("onion.step").into_owned().into(),
                value,
                text: self.interval_text(value),
                limits: 1..=if timed { u16::MAX } else { 100 },
                step: 1,
            },
            move |s, v| s.range_mut(timed).interval = v,
        )
    }
}

pub(super) struct Colors {
    document: DocumentId,
    fields: [Entity<ColorPickerState>; 2],
    _subscriptions: Vec<Subscription>,
}

impl FunctionEditor {
    fn change_onion(
        &mut self,
        document: DocumentId,
        edit: impl FnOnce(&mut OnionSkin),
        cx: &mut Context<Self>,
    ) {
        let _ = self.owner.update(cx, |host, _| {
            if host.editor.active_id() == Some(document) {
                host.editor.edit_onion(edit);
                host.request_preview_for_input(frame_trace::current_input());
            }
        });
        cx.notify();
    }

    pub(super) fn onion_buttons(
        &self,
        axis: Option<OnionAxis>,
        cx: &Context<Self>,
    ) -> Option<ToolbarGroup> {
        let target = self.target(cx)?;
        let controls = Controls::new(self, target.document, cx);
        let toggle = controls.clone();
        let group = ToolbarGroup::new("onion-tools")
            .label(t!("onion.title"))
            .gap_0()
            .flex_shrink_0()
            .content(
                compact::header_button(compact::toggle(
                    Button::new("onion-toggle"),
                    axis.is_some(),
                ))
                .border_1()
                .rounded_tr(px(0.))
                .rounded_br(px(0.))
                .icon(IconName::Layers)
                .tooltip(t!("onion.title"))
                .accessibility_label(t!("onion.title"))
                .on_click(move |_, _, cx| {
                    toggle.change(cx, |s| s.settings.enabled = !s.settings.enabled)
                }),
            )
            .content(
                Popover::new("onion-options")
                    .anchor(Anchor::BottomRight)
                    .p_0()
                    .trigger(
                        compact::header_button(Button::new("onion-settings"))
                            .border_1()
                            .ml(-px(1.))
                            .rounded_tl(px(0.))
                            .rounded_bl(px(0.))
                            .icon(IconName::ChevronDown)
                            .tooltip(t!("onion.settings"))
                            .accessibility_label(t!("onion.settings")),
                    )
                    .content(move |_, window, cx| {
                        controls
                            .options(axis.as_ref(), window, cx)
                            .unwrap_or_else(div)
                    }),
            );
        Some(group)
    }

    fn onion_pickers(
        &mut self,
        document: DocumentId,
        colors: [u32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Entity<ColorPickerState>; 2] {
        if self
            .onion_colors
            .as_ref()
            .is_none_or(|c| c.document != document)
        {
            let mut subscriptions = Vec::new();
            let fields = std::array::from_fn(|i| {
                let picker = cx.new(|cx| ColorPickerState::new(rgb(colors[i]), false, window, cx));
                let mut initial = colors[i];
                subscriptions.push(cx.subscribe(
                    &picker,
                    move |this, _, e: &ColorPickerEvent, cx| {
                        let Some(owner) = this.owner.upgrade() else {
                            return;
                        };
                        let editor = &owner.read(cx).editor;
                        if editor.active_id() != Some(document) {
                            return;
                        }
                        let current = editor.document().unwrap().onion.settings.colors[i];
                        let value = match e {
                            ColorPickerEvent::Begin => {
                                initial = current;
                                return;
                            }
                            ColorPickerEvent::Preview(c) | ColorPickerEvent::Commit(c) => {
                                let [r, g, b] = crate::theme::to_rgb8(*c);
                                u32::from_be_bytes([0, r, g, b])
                            }
                            ColorPickerEvent::Cancel => initial,
                            ColorPickerEvent::Reset => OnionSettings::default().colors[i],
                        };
                        if current != value {
                            this.change_onion(document, |s| s.settings.colors[i] = value, cx);
                        }
                    },
                ));
                picker
            });
            self.onion_colors = Some(Colors {
                document,
                fields,
                _subscriptions: subscriptions,
            });
        }
        let fields = self.onion_colors.as_ref().unwrap().fields.clone();
        for (i, label) in [t!("onion.before"), t!("onion.after")]
            .into_iter()
            .enumerate()
        {
            fields[i].update(cx, |state, cx| {
                state.sync(rgb(colors[i]), label, false, window, cx)
            });
        }
        fields
    }
}
