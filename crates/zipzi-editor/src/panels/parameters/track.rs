use super::{
    drag::TrackPress,
    view::{LinkedPadState, LinkedRole},
    *,
};
use crate::ui::{compact, keyframe_mark::KeyframeMark};

const TRACK_HEIGHT: f32 = 2.;
const MARKER_SIZE: f32 = 10.;
const HANDLE_HIT_SIZE: f32 = 16.;
pub(super) const PAD_VERTICAL_INSET: f32 = 6.;

pub(super) fn parameter_step(parameter: &ParameterValue) -> f32 {
    let span = parameter.maximum - parameter.minimum;
    10_f32
        .powi(-(parameter.decimal_places as i32))
        .min(span)
        .max(span / 1000.)
        .max(f32::EPSILON)
}

pub(super) fn value_from_fraction(parameter: &ParameterValue, fraction: f32) -> f32 {
    let fraction = fraction.clamp(0., 1.);
    if fraction <= 0. {
        return parameter.minimum;
    }
    if fraction >= 1. {
        return parameter.maximum;
    }
    let raw = parameter.minimum + (parameter.maximum - parameter.minimum) * fraction;
    let step = parameter_step(parameter);
    ((raw / step).round() * step).clamp(parameter.minimum, parameter.maximum)
}

pub(super) fn pad_full_bounds(row_bounds: Bounds<Pixels>, role: LinkedRole) -> Bounds<Pixels> {
    let origin = match role {
        LinkedRole::Top => row_bounds.origin,
        LinkedRole::Bottom => point(
            row_bounds.origin.x,
            row_bounds.origin.y - row_bounds.size.height,
        ),
    };
    Bounds::new(
        origin,
        size(row_bounds.size.width, row_bounds.size.height * 2.),
    )
}

pub(super) fn pad_values_at_position(
    top: &ParameterValue,
    bottom: &ParameterValue,
    full_bounds: Bounds<Pixels>,
    position: Point<Pixels>,
    cx: &App,
) -> (f32, f32) {
    let width = full_bounds.size.width.max(px(1.));
    let inset = crate::ui::compact::scaled(PAD_VERTICAL_INSET, cx);
    let grid_top = full_bounds.top() + inset;
    let grid_height = (full_bounds.size.height - inset * 2.).max(px(1.));
    let x_fraction = ((position.x - full_bounds.left()) / width).clamp(0., 1.);
    let y_fraction = (1. - (position.y - grid_top) / grid_height).clamp(0., 1.);
    (
        value_from_fraction(top, x_fraction),
        value_from_fraction(bottom, y_fraction),
    )
}

pub(super) fn parameter_track(
    slider: &Entity<SliderState>,
    parameter: &ParameterValue,
    visual: &ParameterVisual,
    value: f32,
    animation: bool,
    disabled: bool,
    theme: &gpui_kit::component::Theme,
    panel: WeakEntity<ParametersPanel>,
    document_id: Option<DocumentId>,
) -> AnyElement {
    let disabled = disabled || parameter.maximum <= parameter.minimum;
    let marks = track_marks(
        parameter,
        visual,
        value,
        animation,
        theme,
        (!disabled).then(|| (slider.clone(), panel.clone(), document_id)),
    );
    div()
        .w_full()
        .h(crate::ui::compact::rem(crate::ui::compact::ROW))
        .when(!disabled && !animation, |this| {
            let snap_slider = slider.clone();
            let snap_panel = panel.clone();
            let snap_keys = visual.keys.iter().map(|key| key.value).collect::<Vec<_>>();
            let snap_parameter = parameter.clone();
            this.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                let bounds = snap_slider.read(cx).bounds();
                if bounds.size.width <= px(0.) {
                    return;
                }
                let fraction =
                    ((event.position.x - bounds.left()) / bounds.size.width).clamp(0., 1.);
                let value = snap_parameter.minimum
                    + (snap_parameter.maximum - snap_parameter.minimum) * fraction;
                if let (Some(id), Some(key)) = (
                    document_id,
                    snap_keys
                        .iter()
                        .min_by(|&a, &b| (a - value).abs().total_cmp(&(b - value).abs())),
                ) {
                    cx.stop_propagation();
                    let _ = snap_panel.update(cx, |panel, cx| {
                        panel.apply_values(id, &[(snap_parameter.id.clone(), *key)], window, cx)
                    });
                }
            })
        })
        .child(
            BaseSlider::new(slider)
                .disabled(disabled)
                .w_full()
                .h(crate::ui::compact::rem(crate::ui::compact::ROW))
                .child(
                    div()
                        .id("slider-bar-container")
                        .test_support()
                        .when(!disabled, |this| {
                            let panel = panel.clone();
                            let slider = slider.clone();
                            this.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                                cx.stop_propagation();
                                if let Some(id) = document_id {
                                    let _ = panel.update(cx, |panel, cx| {
                                        panel.begin_slider_drag(
                                            id,
                                            &slider,
                                            event.position,
                                            TrackPress::Bar,
                                            window,
                                            cx,
                                        );
                                    });
                                }
                            })
                        })
                        .w_full()
                        .h(crate::ui::compact::rem(crate::ui::compact::ROW))
                        .flex()
                        .items_center()
                        .child(track_style(SliderIndicator::new(slider), theme).children(marks)),
                ),
        )
        .into_any_element()
}

// Only the authoring track supplies interaction; preview tracks have no input
// handlers or slider state and cannot write back to the document.
type TrackInteraction = (
    Entity<SliderState>,
    WeakEntity<ParametersPanel>,
    Option<DocumentId>,
);

fn track_marks(
    parameter: &ParameterValue,
    visual: &ParameterVisual,
    value: f32,
    animation: bool,
    theme: &gpui_kit::component::Theme,
    interaction: Option<TrackInteraction>,
) -> Vec<AnyElement> {
    let span = parameter.maximum - parameter.minimum;

    let fraction = if span > 0. {
        ((value - parameter.minimum) / span).clamp(0., 1.)
    } else {
        0.
    };
    let cursor_color = cursor_color(
        visual.repeat,
        !visual.keys.is_empty() || !visual.function_sources.is_empty(),
        theme,
    );
    let hint = |key: &zipzi_editor_core::ParameterKey| {
        let mut label = format!("{} = {}", parameter.name, key.value);
        if key.base {
            label.push_str(&format!(" · {}", t!("parameter.base_sample")));
        }
        for property in &key.properties {
            label.push('\n');
            label.push_str(property);
        }
        label
    };
    // Animation uses model keyforms as value references. Pointer input on the
    // marks follows the same motion edit path as the rest of the track.

    let marker_at = |kind: &str, at: f32| {
        let position = if span > 0. {
            ((at - parameter.minimum) / span).clamp(0., 1.)
        } else {
            0.
        };
        div()
            .id(SharedString::from(format!(
                "parameter-{kind}-{}-{at}",
                parameter.id
            )))
            .test_support()
            .absolute()
            .left(relative(position))
            .top(compact::rem((TRACK_HEIGHT - MARKER_SIZE) / 2.))
            .ml(compact::rem(-MARKER_SIZE / 2.))
    };
    let mut marks: Vec<AnyElement> = visual
        .keys
        .iter()
        .map(|key| {
            marker_at("key", key.value)
                .map(|marker| {
                    let label = hint(key);
                    key_marker_style(marker, key.selected, theme)
                        .aria_selected(key.selected)
                        .aria_label(label.clone())
                        .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
                })
                .when_some(
                    interaction.as_ref(),
                    |this, (slider, panel, document_id)| {
                        let slider = slider.clone();
                        let panel = panel.clone();
                        let document_id = *document_id;
                        let key_value = key.value;
                        let parameter_id = parameter.id.clone();
                        this.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                            cx.stop_propagation();
                            if let Some(id) = document_id {
                                let _ = panel.update(cx, |panel, cx| {
                                    if animation {
                                        panel.begin_slider_drag(
                                            id,
                                            &slider,
                                            event.position,
                                            TrackPress::Key(key_value),
                                            window,
                                            cx,
                                        );
                                    } else {
                                        panel.apply_values(
                                            id,
                                            &[(parameter_id.clone(), key_value)],
                                            window,
                                            cx,
                                        );
                                    }
                                });
                            }
                        })
                    },
                )
                .into_any_element()
        })
        .collect();
    // Source keys are visual references. Leave pointer input to the slider
    // and give the editable key priority at a shared coordinate.
    let mut positions = visual
        .function_sources
        .iter()
        .flat_map(|s| s.values.iter().copied())
        .collect::<Vec<_>>();
    positions.sort_by(f32::total_cmp);
    positions.dedup();
    for &at in &positions {
        if visual
            .keys
            .binary_search_by(|key| key.value.total_cmp(&at))
            .is_ok()
        {
            continue;
        }
        marks.push(source_key_marker(marker_at("source", at), theme).into_any_element());
    }
    let current = visual.keys.iter().find(|key| key.value == value);
    let at_key = current.is_some() || positions.contains(&value);

    marks.push(
        div()
            .id(("slider-thumb", 0_u32))
            .when_some(current.map(hint), |thumb, label| {
                thumb.tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
            })
            .test_support()
            .when_some(interaction, |this, (slider, panel, document_id)| {
                this.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    cx.stop_propagation();
                    if let Some(id) = document_id {
                        let _ = panel.update(cx, |panel, cx| {
                            panel.begin_slider_drag(
                                id,
                                &slider,
                                event.position,
                                TrackPress::Thumb,
                                window,
                                cx,
                            );
                        });
                    }
                })
            })
            .absolute()
            .left(relative(fraction))
            .top(crate::ui::compact::rem(
                (TRACK_HEIGHT - HANDLE_HIT_SIZE) / 2.,
            ))
            .ml(crate::ui::compact::rem(-HANDLE_HIT_SIZE / 2.))
            .size(crate::ui::compact::rem(HANDLE_HIT_SIZE))
            .flex()
            .items_center()
            .justify_center()
            .child(cursor_marker(cursor_color, at_key))
            .into_any_element(),
    );
    marks
}

fn track_style<T: Styled>(element: T, theme: &gpui_kit::component::Theme) -> T {
    element
        .relative()
        .w_full()
        .h(crate::ui::compact::rem(TRACK_HEIGHT))
        .bg(track_color(theme))
}

fn track_color(theme: &gpui_kit::component::Theme) -> Hsla {
    theme.muted_foreground.opacity(0.36)
}

pub(super) fn key_marker_style<T: Styled + ParentElement>(
    marker: T,
    highlighted: bool,
    theme: &gpui_kit::component::Theme,
) -> T {
    let color = if highlighted {
        theme.primary
    } else {
        theme.muted_foreground
    };
    marker_style(marker, color)
}

pub(in crate::panels) fn source_key_marker<T: Styled + ParentElement>(
    marker: T,
    theme: &gpui_kit::component::Theme,
) -> T {
    marker_style(marker, source_key_color(theme))
}

fn source_key_color(theme: &gpui_kit::component::Theme) -> Hsla {
    // Keep the fill opaque over the rail, with less contrast than a local key.
    theme.background.blend(theme.muted_foreground.opacity(0.58))
}

fn marker_style<T: Styled + ParentElement>(marker: T, color: Hsla) -> T {
    marker
        .size(compact::rem(MARKER_SIZE))
        .flex()
        .items_center()
        .justify_center()
        .child(
            KeyframeMark::AtPlayhead
                .icon()
                .size(compact::rem(12.))
                .text_color(color),
        )
}

pub(super) fn cursor_color(
    repeat: bool,
    has_keys: bool,
    theme: &gpui_kit::component::Theme,
) -> Hsla {
    if repeat {
        theme.magenta
    } else if !has_keys {
        theme.foreground
    } else if theme.is_dark() {
        gpui::white()
    } else {
        gpui::black()
    }
}

pub(super) fn cursor_marker(color: Hsla, at_key: bool) -> Div {
    div()
        .size(crate::ui::compact::rem(MARKER_SIZE))
        .rounded_full()
        .border_1()
        .border_color(color)
        .when(!at_key, |this| this.bg(color))
}

pub(super) fn parameter_pad_track(
    slider: &Entity<SliderState>,
    linked: &LinkedPadState,
    top_value: f32,
    bottom_value: f32,
    disabled: bool,
    theme: &gpui_kit::component::Theme,
    panel: WeakEntity<ParametersPanel>,
    document_id: Option<DocumentId>,
) -> AnyElement {
    let top_span = linked.top_parameter.maximum - linked.top_parameter.minimum;
    let bottom_span = linked.bottom_parameter.maximum - linked.bottom_parameter.minimum;
    let disabled = disabled || top_span <= 0. || bottom_span <= 0.;
    let role = linked.role;
    let top_id = linked.top_parameter.id.clone();
    let bottom_id = linked.bottom_parameter.id.clone();
    let container_id = match role {
        LinkedRole::Top => format!("parameter-pad-top-{top_id}-{bottom_id}"),
        LinkedRole::Bottom => format!("parameter-pad-bottom-{top_id}-{bottom_id}"),
    };

    let marks = pad_marks(
        linked,
        top_value,
        bottom_value,
        theme,
        (!disabled).then(|| (slider.clone(), panel.clone(), document_id)),
    );

    let snap_slider = slider.clone();
    let snap_panel = panel.clone();
    let snap_top = linked.top_parameter.clone();
    let snap_bottom = linked.bottom_parameter.clone();
    let points = linked.points.clone();

    div()
        .w_full()
        .h(crate::ui::compact::rem(crate::ui::compact::ROW))
        .when(!disabled, |this| {
            this.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                let row_bounds = snap_slider.read(cx).bounds();
                if row_bounds.size.width <= px(0.) {
                    return;
                }
                let full_bounds = pad_full_bounds(row_bounds, role);
                let (x_val, y_val) = pad_values_at_position(
                    &snap_top,
                    &snap_bottom,
                    full_bounds,
                    event.position,
                    cx,
                );
                let distance = |point: &zipzi_editor_core::ParameterGridPoint| {
                    ((point.x - x_val) / top_span).powi(2)
                        + ((point.y - y_val) / bottom_span).powi(2)
                };
                if let Some(id) = document_id
                    && let Some(point) = points
                        .iter()
                        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                {
                    cx.stop_propagation();
                    let _ = snap_panel.update(cx, |panel, cx| {
                        panel.apply_values(
                            id,
                            &[
                                (snap_top.id.clone(), point.x),
                                (snap_bottom.id.clone(), point.y),
                            ],
                            window,
                            cx,
                        );
                    });
                }
            })
        })
        .child(
            BaseSlider::new(slider)
                .disabled(disabled)
                .w_full()
                .h(crate::ui::compact::rem(crate::ui::compact::ROW))
                .child(
                    div()
                        .id(SharedString::from(container_id))
                        .test_support()
                        .relative()
                        .w_full()
                        .h(crate::ui::compact::rem(crate::ui::compact::ROW))
                        .when(!disabled, |this| {
                            let panel = panel.clone();
                            let slider = slider.clone();
                            let top_id = top_id.clone();
                            let bottom_id = bottom_id.clone();
                            this.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                                cx.stop_propagation();
                                if let Some(id) = document_id {
                                    let _ = panel.update(cx, |panel, cx| {
                                        panel.begin_pad_drag(
                                            id,
                                            &top_id,
                                            &bottom_id,
                                            &slider,
                                            role,
                                            event.position,
                                            true,
                                            window,
                                            cx,
                                        );
                                    });
                                }
                            })
                        })
                        .child(
                            // Clip each virtual row vertically, while leaving room for
                            // the endpoint markers and their hit targets horizontally.
                            div()
                                .absolute()
                                .left(crate::ui::compact::rem(-HANDLE_HIT_SIZE / 2.))
                                .right(crate::ui::compact::rem(-HANDLE_HIT_SIZE / 2.))
                                .h(crate::ui::compact::rem(crate::ui::compact::ROW))
                                .overflow_hidden()
                                .child(
                                    SliderIndicator::new(slider)
                                        .relative()
                                        .mx(crate::ui::compact::rem(HANDLE_HIT_SIZE / 2.))
                                        .h(crate::ui::compact::rem(crate::ui::compact::ROW))
                                        .child(
                                            div()
                                                .absolute()
                                                .left_0()
                                                .right_0()
                                                .h(crate::ui::compact::rem(
                                                    crate::ui::compact::ROW * 2.,
                                                ))
                                                .map(|el| match role {
                                                    LinkedRole::Top => el.top_0(),
                                                    LinkedRole::Bottom => el.bottom_0(),
                                                })
                                                .child(
                                                    div()
                                                        .absolute()
                                                        .left_0()
                                                        .right_0()
                                                        .top(crate::ui::compact::rem(
                                                            PAD_VERTICAL_INSET,
                                                        ))
                                                        .bottom(crate::ui::compact::rem(
                                                            PAD_VERTICAL_INSET,
                                                        ))
                                                        .children(marks),
                                                ),
                                        ),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

fn pad_marks(
    linked: &LinkedPadState,
    top_value: f32,
    bottom_value: f32,
    theme: &gpui_kit::component::Theme,
    interaction: Option<TrackInteraction>,
) -> Vec<AnyElement> {
    let top = &linked.top_parameter;
    let bottom = &linked.bottom_parameter;
    let top_span = top.maximum - top.minimum;
    let bottom_span = bottom.maximum - bottom.minimum;
    let x_norm = |v: f32| {
        if top_span > 0. {
            ((v - top.minimum) / top_span).clamp(0., 1.)
        } else {
            0.
        }
    };
    let y_norm = |v: f32| {
        if bottom_span > 0. {
            ((v - bottom.minimum) / bottom_span).clamp(0., 1.)
        } else {
            0.
        }
    };

    let mut x_lines = vec![0., 1.];
    for key in &linked.top_visual.keys {
        x_lines.push(x_norm(key.value));
    }
    x_lines.sort_by(f32::total_cmp);
    x_lines.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

    let mut y_lines = vec![0., 1.];
    for key in &linked.bottom_visual.keys {
        y_lines.push(y_norm(key.value));
    }
    y_lines.sort_by(f32::total_cmp);
    y_lines.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

    let line_color = track_color(theme);
    let mut elements = Vec::new();
    for x in x_lines {
        elements.push(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(x))
                .ml(crate::ui::compact::rem(-TRACK_HEIGHT / 2.))
                .w(crate::ui::compact::rem(TRACK_HEIGHT))
                .bg(line_color)
                .into_any_element(),
        );
    }
    for y in y_lines {
        elements.push(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(relative(1. - y))
                .mt(crate::ui::compact::rem(-TRACK_HEIGHT / 2.))
                .h(crate::ui::compact::rem(TRACK_HEIGHT))
                .bg(line_color)
                .into_any_element(),
        );
    }

    let role_prefix = match linked.role {
        LinkedRole::Top => "parameter-pad-key",
        LinkedRole::Bottom => "parameter-pad-bottom-key",
    };

    for point in linked.points.iter() {
        let (vx, vy) = (point.x, point.y);
        let px_norm = x_norm(vx);
        let py_norm = y_norm(vy);
        let top_id = top.id.clone();
        let bottom_id = bottom.id.clone();
        elements.push(
            div()
                .id(SharedString::from(format!(
                    "{role_prefix}-{top_id}-{bottom_id}-{vx}-{vy}"
                )))
                .test_support()
                .absolute()
                .aria_selected(point.selected)
                .left(relative(px_norm))
                .top(relative(1. - py_norm))
                .ml(crate::ui::compact::rem(-MARKER_SIZE / 2.))
                .mt(crate::ui::compact::rem(-MARKER_SIZE / 2.))
                .map(|marker| key_marker_style(marker, point.selected, theme))
                .when_some(interaction.clone(), |this, (_, panel, document_id)| {
                    this.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        if let Some(id) = document_id {
                            let _ = panel.update(cx, |panel, cx| {
                                panel.apply_values(
                                    id,
                                    &[(top_id.clone(), vx), (bottom_id.clone(), vy)],
                                    window,
                                    cx,
                                )
                            });
                        }
                    })
                })
                .into_any_element(),
        );
    }

    let x_fraction = x_norm(top_value);
    let y_fraction = y_norm(bottom_value);
    let has_keys = !linked.top_visual.keys.is_empty() || !linked.bottom_visual.keys.is_empty();
    let cursor_color = cursor_color(
        linked.top_visual.repeat || linked.bottom_visual.repeat,
        has_keys,
        theme,
    );
    let at_key = linked
        .points
        .iter()
        .any(|point| point.x == top_value && point.y == bottom_value);
    let thumb_id = match linked.role {
        LinkedRole::Top => ("parameter-pad-thumb", 0_u32),
        LinkedRole::Bottom => ("parameter-pad-bottom-thumb", 0_u32),
    };
    let top_id = top.id.clone();
    let bottom_id = bottom.id.clone();
    let role = linked.role;
    elements.push(
        div()
            .id(thumb_id)
            .test_support()
            .when_some(interaction, |this, (slider, panel, document_id)| {
                this.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    cx.stop_propagation();
                    if let Some(id) = document_id {
                        let _ = panel.update(cx, |panel, cx| {
                            panel.begin_pad_drag(
                                id,
                                &top_id,
                                &bottom_id,
                                &slider,
                                role,
                                event.position,
                                false,
                                window,
                                cx,
                            );
                        });
                    }
                })
            })
            .absolute()
            .left(relative(x_fraction))
            .top(relative(1. - y_fraction))
            .ml(crate::ui::compact::rem(-HANDLE_HIT_SIZE / 2.))
            .mt(crate::ui::compact::rem(-HANDLE_HIT_SIZE / 2.))
            .size(crate::ui::compact::rem(HANDLE_HIT_SIZE))
            .flex()
            .items_center()
            .justify_center()
            .child(cursor_marker(cursor_color, at_key))
            .into_any_element(),
    );
    elements
}

#[cfg(test)]
mod tests {
    use super::{cursor_color, source_key_color, track_color};
    use crate::theme::{self, ColorTheme};
    use gpui_kit::{TestAppContext, component::ActiveTheme};

    #[gpui_kit::test]
    fn parameter_key_contrast_follows_the_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            for choice in ColorTheme::ALL {
                theme::change(choice, cx);
                let theme = cx.theme();
                let rail = theme.background.blend(track_color(theme));
                let source = source_key_color(theme);
                let local = theme.muted_foreground;
                let cursor = cursor_color(false, true, theme);
                assert_eq!(source.a, 1.);
                if theme.is_dark() {
                    assert!(rail.l < source.l && source.l < local.l);
                    assert_eq!(cursor, gpui::white());
                } else {
                    assert!(rail.l > source.l && source.l > local.l);
                    assert_eq!(cursor, gpui::black());
                }
            }
        });
    }
}
