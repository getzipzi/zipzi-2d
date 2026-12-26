//! Sampling and appearance controls for the onion skin popover.
use super::*;
use gpui_kit::component::checkbox::Checkbox;

fn row() -> Div {
    div()
        .flex()
        .items_center()
        .gap(compact::rem(6.))
        .flex_shrink_0()
}

fn caption(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .w(compact::rem(74.))
        .flex_shrink_0()
        .text_color(cx.theme().muted_foreground)
        .child(label.into())
}

fn section(cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(compact::rem(6.))
        .flex_shrink_0()
        .border_t_1()
        .border_color(cx.theme().border)
        .pt(compact::rem(8.))
}

impl Controls {
    fn choice(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        selected: bool,
        edit: impl Fn(&mut OnionSettings) + 'static,
    ) -> Button {
        let controls = self.clone();
        compact::toggle(Button::new(id), selected)
            .label(label)
            .flex_1()
            .min_w_0()
            .px(compact::rem(4.))
            .on_click(move |_, _, cx| {
                if !selected {
                    controls.change(cx, |s| edit(&mut s.settings));
                }
            })
    }

    fn check(
        &self,
        id: &'static str,
        name: impl Into<SharedString>,
        settings: OnionSettings,
        field: fn(&mut OnionSettings) -> &mut bool,
    ) -> Checkbox {
        let controls = self.clone();
        let mut settings = settings;
        Checkbox::new(id)
            .xsmall()
            .label(name.into())
            .checked(*field(&mut settings))
            .gap(compact::rem(4.))
            .h(compact::rem(20.))
            .items_center()
            .on_change(move |checked, _, cx| {
                controls.change(cx, |s| *field(&mut s.settings) = *checked)
            })
    }

    fn sampling(&self, s: OnionSettings, cx: &App) -> Div {
        let timed = self.fps.is_some();
        let range = s.range(timed);
        let fixed = range.sampling == OnionSampling::Interval;
        let modes = row()
            .child(caption(t!("onion.sampling"), cx))
            .child(
                self.choice("onion-interval", t!("onion.uniform"), fixed, move |s| {
                    s.range_mut(timed).sampling = OnionSampling::Interval
                }),
            )
            .child(self.choice(
                "onion-keys",
                if timed {
                    t!("onion.keyframes")
                } else {
                    t!("onion.keys")
                },
                !fixed,
                move |s| s.range_mut(timed).sampling = OnionSampling::Keys,
            ));
        let mut group = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(compact::rem(6.))
            .child(modes);
        if fixed {
            let choices = if timed { [1, 2, 3, 5] } else { [5, 10, 20, 25] };
            let presets = choices
                .into_iter()
                .zip([
                    "onion-step-a",
                    "onion-step-b",
                    "onion-step-c",
                    "onion-step-d",
                ])
                .map(|(value, id)| {
                    let text = if timed {
                        value.to_string()
                    } else {
                        format!("{value}%")
                    };
                    self.choice(id, text, range.interval == value, move |s| {
                        s.range_mut(timed).interval = value
                    })
                    .tooltip(self.interval_text(value))
                });
            group = group.child(
                row()
                    .child(caption(t!("onion.step"), cx))
                    .child(self.interval_control("step", s))
                    .child(row().gap(compact::rem(2.)).flex_1().children(presets)),
            );
        } else {
            group = group.child(
                row()
                    .min_h(compact::rem(20.))
                    .child(caption(t!("onion.step"), cx))
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("onion.variable")),
                    ),
            );
        }
        group
    }

    fn appearance(&self, s: OnionSettings, cx: &App) -> Div {
        let modes = [
            ("onion-original", t!("onion.original"), OnionImage::Original),
            ("onion-tint", t!("onion.tint"), OnionImage::Tint),
            ("onion-solid", t!("onion.solid"), OnionImage::Silhouette),
            ("onion-outline", t!("onion.outline"), OnionImage::Outline),
            ("onion-none", t!("onion.none"), OnionImage::None),
        ];
        section(cx)
            .child(
                row()
                    .child(caption(t!("onion.scope"), cx))
                    .child(self.choice(
                        "onion-affected",
                        t!("onion.affected"),
                        !s.all_objects,
                        |s| s.all_objects = false,
                    ))
                    .child(
                        self.choice("onion-all", t!("onion.all"), s.all_objects, |s| {
                            s.all_objects = true
                        }),
                    ),
            )
            .child(
                row().child(caption(t!("onion.image"), cx)).child(
                    row()
                        .flex_1()
                        .gap(compact::rem(2.))
                        .children(modes.into_iter().map(|(id, name, mode)| {
                            self.choice(id, name, s.image == mode, move |s| s.image = mode)
                                .flex_auto()
                        })),
                ),
            )
            .child(
                row()
                    .child(caption(t!("onion.alpha"), cx))
                    .child(self.stepper(
                        "alpha",
                        Stepper {
                            label: t!("onion.alpha").into_owned().into(),
                            value: s.opacity_percent.into(),
                            text: format!("{}%", s.opacity_percent),
                            limits: 0..=100,
                            step: 5,
                        },
                        |s, v| s.opacity_percent = v as u8,
                    ))
                    .child(div().flex_1())
                    .child(self.check("onion-fade", t!("onion.fade"), s, |s| &mut s.fade)),
            )
            .child(
                row().child(caption(t!("onion.guides"), cx)).child(
                    row()
                        .flex_1()
                        .justify_between()
                        .child(self.check("onion-mesh", t!("onion.mesh"), s, |s| &mut s.meshes))
                        .child(self.check("onion-bones", t!("onion.bones"), s, |s| &mut s.bones))
                        .child(
                            self.check("onion-deformers", t!("onion.deformers"), s, |s| {
                                &mut s.deformers
                            }),
                        ),
                ),
            )
    }

    pub(super) fn options(
        &self,
        axis: Option<&OnionAxis>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Div> {
        let panel = self.panel.upgrade()?;
        let host = panel.read(cx).owner.upgrade()?;
        let editor = &host.read(cx).editor;
        if editor.active_id() != Some(self.document) {
            return None;
        }
        let skin = &editor.document()?.onion;
        let s = skin.settings;
        let timed = self.fps.is_some();
        let range = s.range(timed);
        let clear = axis.filter(|axis| !skin.pins(axis).is_empty()).cloned();
        let fields = panel.update(cx, |this, cx| {
            this.onion_pickers(self.document, s.colors, window, cx)
        });
        let reset = self.clone();
        let header = row()
            .child(self.check("onion-enable", t!("onion.title"), s, |s| &mut s.enabled))
            .child(div().flex_1())
            .when_some(clear, |r, axis| {
                let control = self.clone();
                r.child(
                    compact::header_button(Button::new("onion-clear"))
                        .ghost()
                        .label(t!("onion.clear"))
                        .on_click(move |_, _, cx| control.change(cx, |s| s.clear_pins(&axis))),
                )
            })
            .child(
                compact::header_button(Button::new("onion-reset"))
                    .ghost()
                    .icon(IconName::RotateCcw)
                    .tooltip(t!("onion.reset"))
                    .accessibility_label(t!("onion.reset"))
                    .on_click(move |_, _, cx| {
                        reset.change(cx, |skin| {
                            let other = skin.settings.range(!timed);
                            skin.settings = OnionSettings {
                                enabled: skin.settings.enabled,
                                ..Default::default()
                            };
                            *skin.settings.range_mut(!timed) = other;
                        });
                    }),
            );
        let sides = [("before", t!("onion.before")), ("after", t!("onion.after"))]
            .into_iter()
            .enumerate()
            .map(|(i, (id, label))| {
                let count = range.counts[i];
                let text = if timed {
                    self.interval_text(count.into())
                } else {
                    count.to_string()
                };
                row()
                    .child(caption(label.clone(), cx))
                    .child(self.stepper(
                        id,
                        Stepper {
                            label: format!("{label} · {}", t!("onion.count")).into(),
                            value: count.into(),
                            text,
                            limits: 0..=OnionSettings::MAX_COUNT.into(),
                            step: 1,
                        },
                        move |s, v| s.range_mut(timed).counts[i] = v as u8,
                    ))
                    .child(
                        div().min_w_0().flex_1().child(
                            ColorField::new(format!("onion-color-{i}"), &fields[i])
                                .reset_color(rgb(OnionSettings::default().colors[i])),
                        ),
                    )
            });
        let body = div()
            .id("onion-options-body")
            .test_support()
            .role(Role::Dialog)
            .aria_label(t!("onion.settings").into_owned())
            .flex()
            .flex_col()
            .gap(compact::rem(8.))
            .p(compact::rem(10.))
            .text_size(compact::rem(compact::BODY))
            .w(compact::scaled(362., cx).min(window.viewport_size().width - px(16.)))
            .max_h(window.viewport_size().height - px(24.))
            .overflow_y_scroll()
            .child(header)
            .child(self.sampling(s, cx))
            .children(sides)
            .child(self.appearance(s, cx))
            .child(
                section(cx).child(
                    row()
                        .justify_between()
                        .flex_wrap()
                        .child(self.check("onion-above", t!("onion.above"), s, |s| &mut s.above))
                        .child(self.check("onion-play", t!("onion.play"), s, |s| &mut s.playback))
                        .when(timed, |r| {
                            r.child(
                                self.check("onion-wrap", t!("onion.wrap"), s, |s| {
                                    &mut s.wrap_frames
                                })
                                .tooltip(t!("onion.wrap_hint")),
                            )
                        }),
                ),
            );
        Some(div().child(body))
    }
}
