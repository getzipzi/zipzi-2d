use super::*;
use crate::ui::color_picker::ColorField;
use gpui_kit::{
    assets::IconName,
    base::{Disableable, StyledExt},
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        dialog::DialogFooter,
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
};

fn row(label: &str, control: impl IntoElement, cx: &App) -> Div {
    compact::inline_property_row(t!(label).into_owned(), control, cx)
}

fn field(
    id: &'static str,
    state: &Entity<InputState>,
    disabled: bool,
    unit: &'static str,
) -> Input {
    compact::input(Input::new(state).id(id))
        .when(!unit.is_empty(), |el| el.suffix(unit))
        .disabled(disabled)
}

fn choice<T: Copy + Eq + 'static>(
    id: &'static str,
    choices: impl AsRef<[(T, SharedString)]> + 'static,
    current: T,
    panel: &ExportDialog,
    cx: &Context<ExportDialog>,
    select: fn(&mut ExportDialog, T, &mut Window, &mut Context<ExportDialog>),
) -> AnyElement {
    let owner = cx.weak_entity();
    let label = choices
        .as_ref()
        .iter()
        .find(|(value, _)| *value == current)
        .unwrap()
        .1
        .clone();
    let trigger = compact::button(Button::new(id))
        .label(label)
        .dropdown_caret(true)
        .w_full();
    if panel.selecting_destination() {
        return trigger.disabled(true).into_any_element();
    }
    trigger
        .dropdown_menu(move |menu, _, _| {
            choices
                .as_ref()
                .iter()
                .fold(compact::menu(menu), |menu, (value, label)| {
                    let value = *value;
                    let owner = owner.clone();
                    menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(value == current)
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |panel, cx| {
                                    if !panel.selecting_destination() && value != current {
                                        select(panel, value, window, cx);
                                        panel.invalidate(cx);
                                    }
                                });
                            }),
                    )
                })
        })
        .into_any_element()
}

impl ExportDialog {
    fn settings(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let disabled = self.selecting_destination();
        let size = choice(
            "render-size",
            [
                (SizeMode::Hd, "1920 × 1080".into()),
                (SizeMode::Uhd, "3840 × 2160".into()),
                (SizeMode::Custom, t!("render_export.custom_size").into()),
                (
                    SizeMode::MotionBounds,
                    t!("render_export.motion_bounds").into(),
                ),
            ],
            self.size_mode,
            self,
            cx,
            |panel, mode, _, _| panel.size_mode = mode,
        );
        let format = choice(
            "render-format",
            [
                (Some(RenderCodec::H264), "MP4 · H.264".into()),
                (Some(RenderCodec::Hevc), "MP4 · HEVC".into()),
                (None, t!("render_export.png").into()),
            ],
            self.output,
            self,
            cx,
            |panel, output, _, _| panel.output = output,
        );
        let range = choice(
            "render-range",
            [
                (RangeKind::Full, t!("render_export.full").into()),
                (RangeKind::Frames, t!("render_export.author_frames").into()),
                (RangeKind::Seconds, t!("render_export.seconds").into()),
            ],
            self.range,
            self,
            cx,
            |panel, range, _, _| panel.range = range,
        );
        let color_label = t!("render_export.background").into_owned();
        self.color.update(cx, |color, cx| {
            color.sync(
                crate::theme::rgb8(self.background),
                color_label,
                disabled,
                window,
                cx,
            )
        });
        let pair = |left, a, right, b, separator| {
            div()
                .flex()
                .gap_1()
                .items_center()
                .child(div().min_w_0().flex_1().child(field(left, a, disabled, "")))
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(separator),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(field(right, b, disabled, "")),
                )
        };
        let color = div()
            .flex()
            .gap_2()
            .items_center()
            .when(self.output.is_none(), |el| {
                el.child(
                    Checkbox::new("render-transparent")
                        .label(t!("render_export.transparent").into_owned())
                        .checked(self.transparent)
                        .disabled(disabled)
                        .on_click(cx.listener(|panel, checked, _, cx| {
                            panel.transparent = *checked;
                            panel.invalidate(cx);
                        })),
                )
            })
            .when(self.output.is_some() || !self.transparent, |el| {
                el.child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(ColorField::new("render-background", &self.color)),
                )
            });
        div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .child(row(
                "render_export.motion",
                choice(
                    "render-motion",
                    self.motions
                        .iter()
                        .enumerate()
                        .map(|(i, motion)| (i, SharedString::from(motion.name.clone())))
                        .collect::<Vec<_>>(),
                    self.selected,
                    self,
                    cx,
                    Self::select_motion,
                ),
                cx,
            ))
            .child(row("render_export.format", format, cx))
            .child(row("render_export.size", size, cx))
            .when(self.size_mode == SizeMode::Custom, |el| {
                el.child(row(
                    "render_export.dimensions",
                    pair(
                        "render-width",
                        &self.fields.width,
                        "render-height",
                        &self.fields.height,
                        "×",
                    ),
                    cx,
                ))
            })
            .when(self.size_mode == SizeMode::MotionBounds, |el| {
                el.child(row(
                    "render_export.scale",
                    field("render-scale", &self.fields.scale, disabled, "×"),
                    cx,
                ))
            })
            .child(row("render_export.background", color, cx))
            .child(div().my_1().h(px(1.)).bg(cx.theme().border))
            .child(row(
                "render_export.fps",
                field("render-fps", &self.fields.fps, disabled, "fps"),
                cx,
            ))
            .child(row("render_export.range", range, cx))
            .when(self.range != RangeKind::Full, |el| {
                let limits = if self.range == RangeKind::Frames {
                    &self.fields.frames
                } else {
                    &self.fields.seconds
                };
                el.child(row(
                    "render_export.interval",
                    pair("render-start", &limits[0], "render-end", &limits[1], "–"),
                    cx,
                ))
            })
            .child(
                div()
                    .mt_1()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .pt_2()
                    .child(
                        compact::button(Button::new("render-advanced"))
                            .ghost()
                            .icon(if self.advanced {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .label(t!("render_export.advanced"))
                            .on_click(cx.listener(|panel, _, _, cx| {
                                panel.advanced = !panel.advanced;
                                cx.notify();
                            })),
                    ),
            )
            .when(self.advanced, |el| el.child(self.advanced_settings(cx)))
    }

    fn advanced_settings(&self, cx: &Context<Self>) -> Div {
        let disabled = self.selecting_destination();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(self.output.is_some(), |el| {
                el.child(row(
                    "render_export.quality",
                    choice(
                        "render-quality",
                        [
                            (QualityMode::High, t!("render_export.high_quality").into()),
                            (QualityMode::Standard, t!("render_export.standard").into()),
                            (QualityMode::Bitrate, t!("render_export.bitrate").into()),
                        ],
                        self.quality,
                        self,
                        cx,
                        |panel, quality, window, cx| {
                            if quality == QualityMode::Bitrate
                                && panel.fields.bitrate.read(cx).value().trim().is_empty()
                                && let Some(bits) =
                                    panel.plan.as_ref().and_then(|p| p.movie.as_ref()?.bitrate)
                            {
                                panel.fields.bitrate.update(cx, |field, cx| {
                                    field.set_value(
                                        (f64::from(bits) / 1_000_000.).to_string(),
                                        window,
                                        cx,
                                    )
                                });
                            }
                            panel.quality = quality;
                        },
                    ),
                    cx,
                ))
                .when(self.quality == QualityMode::Bitrate, |el| {
                    el.child(row(
                        "render_export.bitrate",
                        field("render-bitrate", &self.fields.bitrate, disabled, "Mb/s"),
                        cx,
                    ))
                })
            })
            .when(
                self.size_mode != SizeMode::MotionBounds && self.output_rect.is_none(),
                |el| {
                    el.child(row(
                        "render_export.padding",
                        field("render-padding", &self.fields.padding, disabled, ""),
                        cx,
                    ))
                },
            )
            .when(
                self.motions[self.selected].looping && self.range == RangeKind::Full,
                |el| {
                    el.child(row(
                        "render_export.cycles",
                        field("render-cycles", &self.fields.cycles, disabled, ""),
                        cx,
                    ))
                    .child(
                        Checkbox::new("render-exact-loop")
                            .label(t!("render_export.exact_loop").into_owned())
                            .checked(self.exact_loop)
                            .disabled(disabled)
                            .on_click(cx.listener(|panel, checked, _, cx| {
                                panel.exact_loop = *checked;
                                panel.invalidate(cx);
                            })),
                    )
                },
            )
    }

    fn framing_panel(&self, width: Pixels, cx: &mut Context<Self>) -> Div {
        let manual = self.size_mode != SizeMode::MotionBounds;
        let enabled = manual
            && !self.selecting_destination()
            && self.plan.as_ref().is_some_and(|p| p.view.is_some());
        let background = (self.output.is_some() || !self.transparent).then_some(self.background);
        self.calibration
            .update(cx, |cal, cx| cal.set_appearance(enabled, background, cx));
        div()
            .min_w_0()
            .w(width)
            .max_w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .relative()
                    .child(self.calibration.clone())
                    .when(manual, |stage| {
                        let label = t!("render_export.auto_fit");
                        let size = compact::rem(24.);
                        stage.child(
                            div()
                                .absolute()
                                .top(compact::rem(8.))
                                .right(compact::rem(8.))
                                .child(
                                    compact::button(Button::new("render-fit"))
                                        .size(size)
                                        .min_w(size)
                                        .p_0()
                                        .icon(IconName::Scan)
                                        .tooltip(label.clone())
                                        .accessibility_label(label)
                                        .disabled(
                                            self.selecting_destination()
                                                || self.output_rect.is_none(),
                                        )
                                        .on_click(cx.listener(|panel, _, _, cx| {
                                            panel.output_rect = None;
                                            panel.invalidate(cx);
                                        })),
                                ),
                        )
                    }),
            )
            .when(manual, |panel| {
                panel.child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(t!("render_export.calibrate_hint")),
                )
            })
    }
}

impl Render for ExportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = window.viewport_size().width >= compact::scaled(740., cx);
        let width = if wide {
            compact::scaled(432., cx).min(window.viewport_size().width * 0.48)
        } else {
            compact::scaled(432., cx).min((window.viewport_size().width - px(80.)).max(px(120.)))
        };
        div()
            .id("animation-render-export")
            .test_support()
            .w_full()
            .flex()
            .gap_5()
            .when(!wide, |el| el.flex_col())
            .child(self.framing_panel(width, cx))
            .child(self.settings(window, cx))
    }
}

pub(super) struct ExportFooter {
    pub(super) view: Entity<ExportDialog>,
    pub(super) _subscription: Subscription,
}

impl Render for ExportFooter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.view.read(cx);
        let can_export = panel.active.is_none()
            && !panel.selecting_destination()
            && panel.plan.as_ref().is_some_and(|p| p.supported);
        let replace = panel.replace.clone();
        let status = if let Some(path) = &replace {
            Some(t!("project.replace", path = path.display()).into_owned())
        } else if panel.message.is_none() && panel.plan.is_none() {
            Some(t!("render_export.preparing").into_owned())
        } else {
            panel.message.clone().or_else(|| {
                panel.plan.as_ref().and_then(|p| {
                    p.view.map(|view| {
                        format!(
                            "{} × {} · {} {} · {:.2} s",
                            view.width,
                            view.height,
                            p.time.frame_count,
                            t!("render_export.frames"),
                            p.time.display_seconds
                        )
                    })
                })
            })
        };
        let write = self.view.clone();
        let close = self.view.clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(
                panel
                    .plan
                    .iter()
                    .flat_map(|plan| plan.issues.iter())
                    .map(|issue| {
                        div()
                            .text_color(if issue.blocking {
                                cx.theme().danger
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(issue.message.clone())
                    }),
            )
            .child(
                DialogFooter::new()
                    .items_center()
                    .when_some(status, |bar, status| {
                        bar.child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_color(cx.theme().muted_foreground)
                                .child(status),
                        )
                    })
                    .child(
                        compact::button(Button::new("render-close"))
                            .label(t!("project.cancel"))
                            .disabled(panel.picking)
                            .on_click(move |_, window, cx| {
                                if close.read(cx).replace.is_some() {
                                    close.update(cx, |panel, cx| {
                                        panel.replace = None;
                                        cx.notify();
                                    });
                                } else if !close.read(cx).selecting_destination() {
                                    window.close_dialog(cx);
                                }
                            }),
                    )
                    .child(
                        compact::button(Button::new("render-write"))
                            .primary()
                            .label(if replace.is_some() {
                                t!("project.replace_action")
                            } else {
                                t!("render_export.export")
                            })
                            .disabled(!can_export && replace.is_none())
                            .on_click(move |_, window, cx| {
                                write.update(cx, |panel, cx| {
                                    if let Some(path) = panel.replace.clone() {
                                        panel.write(path, window, cx);
                                    } else {
                                        panel.choose_destination(window, cx);
                                    }
                                })
                            }),
                    ),
            )
    }
}
