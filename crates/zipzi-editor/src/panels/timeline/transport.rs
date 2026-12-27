use super::*;
use gpui_kit::component::Icon;
use zipzi_editor_core::CommandId;

fn time_readouts(
    time: f32,
    duration: Option<f32>,
    fps: Option<f32>,
    seconds: bool,
    compact: bool,
) -> (String, String) {
    let seconds_label = match duration.filter(|_| !compact || !seconds) {
        Some(end) => format!("{time:.3} / {end:.3} s"),
        None => format!("{time:.3} s"),
    };
    let frames_label = fps.map_or_else(
        || "—".into(),
        |fps| {
            let frame = |t: f32| {
                let tenths = t * fps * 10.;
                // Preserve exact frame seeks that lost precision on conversion to seconds.
                let nearest = tenths.round() / 10.;
                if nearest / fps == t {
                    nearest.to_string()
                } else {
                    (tenths.trunc() / 10.).to_string()
                }
            };
            let current = frame(time);
            let unit = t!("timeline.frames_label");
            match duration.filter(|_| !compact || seconds) {
                Some(end) => format!("{current} / {} {unit}", frame(end)),
                None => format!("{current} {unit}"),
            }
        },
    );
    if seconds {
        (seconds_label, frames_label)
    } else {
        (frames_label, seconds_label)
    }
}

// The size class and the time slot must never depend on the playhead.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub modes: bool,
    pub captions: bool,
    pub speed: bool,
    pub keys: bool,
    pub looping: bool,
    pub total: bool,
}

impl Layout {
    fn fit(width: Pixels, slot: Pixels, cx: &App) -> Self {
        // Reserve the same space on both sides of transport + readout.
        let room = (width - slot).as_f32() / compact::scale(cx);
        Self {
            modes: room >= 560.,
            captions: room >= 720.,
            speed: room >= 380.,
            keys: room >= 270.,
            looping: room >= 224.,
            total: room >= 195.,
        }
    }
}

fn slot_width(
    duration: Option<f32>,
    fps: Option<f32>,
    seconds: bool,
    compact: bool,
    window: &mut Window,
    cx: &App,
) -> Pixels {
    let (end, _) = time_readouts(
        duration.unwrap_or_default(),
        duration,
        fps,
        seconds,
        compact,
    );
    let (current, suffix) = end.split_once(' ').unwrap_or((&end, ""));
    let digits = current.split('.').next().unwrap().len();
    let sample = format!(
        "{}.{} {suffix}",
        "8".repeat(digits),
        if seconds { "888" } else { "8" }
    );
    let mut font = window.text_style().font();
    font.family = ".AppleSystemUIFontMonospaced".into();
    drawing::shape_label(
        window,
        font,
        compact::scaled(compact::CAPTION, cx),
        sample,
        cx.theme().foreground,
    )
    .width
    .ceil()
        + px(2.)
}

impl FunctionEditor {
    pub(super) fn toolbar(
        &mut self,
        add: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let allowed = self.allowed(window, cx);
        let owner = self.owner.upgrade().unwrap();
        let view = owner.read(cx);
        let animation = view.editor.animation();
        let document = view.editor.active_id();
        let playing = animation.is_some_and(|a| a.playing && !a.physics_preview.manual);
        let mode = animation.map_or(AnimationPreviewMode::default(), |a| a.preview_mode);
        let looping = animation.is_none_or(|a| a.preview_loop);
        let resource = view.editor.document().and_then(|document| {
            document
                .animation_catalog()
                .motions
                .iter()
                .find(|r| animation.is_some_and(|a| a.motion.as_ref() == Some(&r.selection)))
                .cloned()
        });
        let snapshot = view.displayed_animation();
        let position = snapshot.and_then(|frame| {
            frame.motion_positions.iter().find(|position| {
                resource
                    .as_ref()
                    .is_some_and(|r| position.motion_id == r.selection.clip_id)
            })
        });
        let ranged = view
            .editor
            .timeline_view()
            .and_then(TimelineViewState::loop_range)
            .is_some_and(|range| range.enabled);
        let time = if playing && !ranged {
            position.map_or_else(|| snapshot.map_or(0., |s| s.time), |p| p.local_time)
        } else {
            animation.map_or(0., |a| a.edit_time)
        };
        let duration = resource.as_ref().map(|r| {
            view.editor
                .document()
                .and_then(|document| document.motion_duration(&r.selection.clip_id))
                .unwrap_or(r.duration)
        });
        let fps = resource.as_ref().map(|r| r.fps);
        let full = slot_width(duration, fps, self.seconds, false, window, cx);
        let layout = Layout::fit(
            self.toolbar_width.unwrap_or(window.viewport_size().width),
            full,
            cx,
        );
        let compact = !layout.total && !matches!(self.gesture(), Some(input::Gesture::Duration(_)));
        let slot = if compact {
            slot_width(duration, fps, self.seconds, true, window, cx)
        } else {
            full
        };
        let (time_label, mut time_hint) = time_readouts(time, duration, fps, self.seconds, compact);
        if mode == AnimationPreviewMode::Result && resource.as_ref().is_some_and(|r| r.looping) {
            let cycle = position.map_or(1, |p| p.loop_index + 1);
            time_hint = format!("{time_hint} · {} {cycle}", t!("workspace.cycle"));
        }
        let mut transport = Vec::new();
        for (id, command, icon, hint) in [
            (
                "timeline-previous-key",
                CommandId::TimelinePreviousKey,
                IconName::ChevronsLeft,
                t!("timeline.previous_key"),
            ),
            (
                "animation-play-pause",
                CommandId::PlayPause,
                if playing {
                    IconName::Pause
                } else {
                    IconName::Play
                },
                t!("workspace.play_hint"),
            ),
            (
                "timeline-next-key",
                CommandId::TimelineNextKey,
                IconName::ChevronsRight,
                t!("timeline.next_key"),
            ),
        ] {
            if !layout.keys && command != CommandId::PlayPause {
                continue;
            }
            transport.push(
                compact::header_button(
                    Button::new(id).when(command == CommandId::PlayPause, |button| {
                        button.selected(playing).toggled(playing)
                    }),
                )
                .icon(icon)
                .accessibility_label(hint.clone().into_owned())
                .tooltip(crate::keybindings::with_shortcut(command, &hint, cx))
                .disabled(
                    !allowed
                        || !owner
                            .read(cx)
                            .editor
                            .command_state(owner.read(cx).editor.command(command))
                            .enabled,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.finish_number(cx);
                    window.focus(&this.focus, cx);
                    if command == CommandId::PlayPause {
                        let _ = this.owner.update(cx, |owner, cx| {
                            owner.run_command(CommandId::PlayPause, window, cx)
                        });
                    } else {
                        this.user_command(command, window, cx);
                    }
                })),
            );
        }
        if layout.looping {
            transport.push(
                compact::header_button(compact::toggle(
                    Button::new("animation-preview-loop"),
                    looping,
                ))
                .icon(IconName::Repeat)
                .accessibility_label(t!("timeline.loop_playback").into_owned())
                .tooltip(t!("timeline.loop_hint"))
                .disabled(!allowed || document.is_none())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.activate_tool("loop", window, cx);
                })),
            );
        }
        let transport = compact::group(
            "timeline-transport",
            t!("timeline.playback_group"),
            Axis::Horizontal,
            transport,
        );
        let (curve_tools, view_tools) = self.header_tools(Some(layout), add, window, cx);
        if self.time_hint.read(cx).as_ref() != time_hint {
            self.time_hint.update(cx, |hint, cx| {
                *hint = time_hint.into();
                cx.notify();
            });
        }
        let hint = self.time_hint.clone();
        let time_label: SharedString = time_label.into();
        let time_display = div()
            .id("timeline-time")
            .role(Role::Label)
            .aria_label(time_label.clone())
            .test_support()
            .w(slot)
            .flex_shrink_0()
            .text_right()
            .whitespace_nowrap()
            .text_size(compact::rem(compact::CAPTION))
            .font_family(".AppleSystemUIFontMonospaced")
            .tooltip(move |window, cx| {
                let hint = hint.clone();
                gpui_kit::component::tooltip::Tooltip::element(move |_, cx| {
                    let label = hint.read(cx).clone();
                    div()
                        .id("timeline-time-hint")
                        .role(Role::Label)
                        .aria_label(label.clone())
                        .test_support()
                        .child(label)
                })
                .build(window, cx)
            })
            .child(time_label);
        let center = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(compact::rem(4.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(transport)
            .child(time_display);
        let right = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(compact::rem(4.))
            .when_some(self.error.clone(), |status, error| {
                status.child(
                    div()
                        .id("timeline-error")
                        .test_support()
                        .flex_shrink_0()
                        .text_color(cx.theme().danger)
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(error.clone())
                                .build(window, cx)
                        })
                        .child(Icon::new(IconName::TriangleAlert).xsmall()),
                )
            })
            .when(layout.speed, |right| {
                right.child(self.render_playback_speed(allowed))
            })
            .children(view_tools);
        let panel = cx.weak_entity();
        div()
            .id("timeline-toolbar")
            .on_prepaint(move |bounds, window, cx| {
                let width = bounds.size.width;
                if panel
                    .upgrade()
                    .is_some_and(|p| p.read(cx).toolbar_width != Some(width))
                {
                    window.defer(cx, move |_, cx| {
                        _ = panel.update(cx, |p, cx| {
                            if p.toolbar_width != Some(width) {
                                p.toolbar_width = Some(width);
                                cx.notify();
                            }
                        });
                    });
                }
            })
            .test_support()
            .h(compact::rem(compact::HEADER_CONTROL))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(compact::rem(4.))
            .px_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(curve_tools),
            )
            .child(center)
            .child(right)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::time_readouts;
    use crate::t;

    #[test]
    fn time_readouts_follow_ruler_units_in_full_and_compact_headers() {
        let unit = t!("timeline.frames_label");
        assert_eq!(
            time_readouts(3.25 / 30., None, Some(30.), false, false).0,
            format!("3.2 {unit}")
        );
        assert_eq!(
            time_readouts(49.496 / 30., Some(59.99 / 30.), Some(30.), true, false).1,
            format!("49.4 / 59.9 {unit}")
        );
        let frames = format!("36 / 48 {unit}");
        let seconds = "1.500 / 2.000 s".to_owned();
        let labels = |seconds, compact| time_readouts(1.5, Some(2.), Some(24.), seconds, compact);
        assert_eq!(labels(false, false), (frames.clone(), seconds.clone()));
        assert_eq!(labels(true, false), (seconds.clone(), frames.clone()));
        assert_eq!(labels(false, true), (format!("36 {unit}"), seconds));
        assert_eq!(labels(true, true), ("1.500 s".into(), frames));
    }
}
