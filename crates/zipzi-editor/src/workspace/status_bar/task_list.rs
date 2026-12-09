//! Window-local monitor for background operations.
use super::{
    StatusBar, TaskOutcome,
    task_activity::{FinishedTask, TaskActivity, TaskState},
};
use crate::{t, ui::compact};
use gpui_kit::{
    assets::IconName,
    base::Disableable,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        popover::Popover,
        progress::{Progress, ProgressCircle},
        spinner::Spinner,
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use std::path::Path;

pub(super) const TASK_TRIGGER_WIDTH: f32 = 84.;

impl StatusBar {
    pub(super) fn task_trigger(&self, cx: &Context<Self>) -> AnyElement {
        if self.tasks.is_empty() && self.recent.is_empty() {
            return div().into_any_element();
        }
        let source = cx.weak_entity();
        let content = source.clone();
        let working = self.tasks.iter().any(|task| task.state().is_working());
        let percent = match self.tasks.as_slice() {
            [task] => task.state().percentage(),
            _ => None,
        };
        let (count, detail) = match self.tasks.as_slice() {
            [] => (None, t!("status.recent_tasks").into_owned()),
            [task] => {
                let detail = match &task.source {
                    Some(path) => format!("{} · {}", filename(path), task.detail()),
                    None => task.detail(),
                };
                let detail = match percent {
                    Some(value) => format!("{detail} · {value:.0}%"),
                    None => detail,
                };
                (None, detail)
            }
            tasks => {
                let count = tasks.len();
                let detail = format!("{} · {count}", t!("status.tasks"));
                (Some(count.to_string()), detail)
            }
        };
        let ring_color = cx.theme().progress_bar;
        let indicator = if let Some(value) = percent {
            ProgressCircle::new("status-task-progress-ring")
                .small()
                .color(ring_color)
                .value(value)
                .accessibility_label(detail.clone())
                .into_any_element()
        } else if working {
            div()
                .id("app-status-task-running")
                .test_support()
                .flex()
                .items_center()
                .child(
                    Spinner::new()
                        .icon(Icon::new(IconName::LoaderCircle))
                        .xsmall()
                        .color(ring_color),
                )
                .into_any_element()
        } else if self.tasks.is_empty() {
            Icon::new(IconName::ListTodo)
                .xsmall()
                .text_color(cx.theme().muted_foreground)
                .into_any_element()
        } else {
            div()
                .id("app-status-task-queued")
                .test_support()
                .flex()
                .items_center()
                .child(
                    Icon::new(IconName::Circle)
                        .xsmall()
                        .text_color(cx.theme().muted_foreground),
                )
                .into_any_element()
        };
        Popover::new("status-tasks-popover")
            .anchor(Anchor::BottomRight)
            .open(self.tasks_open)
            .overlay_closable(!self.tasks_pinned)
            .on_open_change(move |open, _, cx| {
                let _ = source.update(cx, |bar, cx| {
                    if *open {
                        bar.tasks_open = true;
                        cx.notify();
                    } else {
                        bar.close_tasks(cx);
                    }
                });
            })
            .p_0()
            .trigger(
                compact::button(Button::new("app-status-tasks"))
                    .ghost()
                    .h(compact::rem(super::STATUS_LINE_HEIGHT))
                    .max_w(compact::rem(TASK_TRIGGER_WIDTH))
                    .px(compact::rem(3.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .gap(compact::rem(4.))
                            .text_color(cx.theme().foreground)
                            .child(indicator)
                            .when_some(count, |row, label| {
                                row.child(
                                    div()
                                        .id("app-status-task-count")
                                        .test_support()
                                        .min_w_0()
                                        .truncate()
                                        .child(label),
                                )
                            }),
                    )
                    .accessibility_label(detail.clone())
                    .tooltip(detail),
            )
            .content(move |_, window, cx| {
                let Some(bar) = content.upgrade() else {
                    return div().into_any_element();
                };
                bar.read(cx).task_list(&bar, window, cx).into_any_element()
            })
            .into_any_element()
    }

    fn task_list(&self, bar: &Entity<Self>, window: &Window, cx: &App) -> impl IntoElement {
        let width = compact::scaled(352., cx).min(window.viewport_size().width - px(20.));
        let height = compact::scaled(320., cx).min(window.viewport_size().height * 0.55);
        let pin = bar.downgrade();
        let clear = bar.downgrade();
        let pinned = self.tasks_pinned;
        let pin_label = t!(if pinned {
            "status.unpin_tasks"
        } else {
            "status.pin_tasks"
        });
        div()
            .id("status-task-list")
            .test_support()
            .w(width)
            .flex()
            .flex_col()
            .text_size(compact::rem(compact::BODY))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(compact::rem(10.))
                    .h(compact::rem(32.))
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t!("status.tasks").into_owned()),
                    )
                    .child(
                        compact::button(Button::new("status-tasks-pin"))
                            .ghost()
                            .icon(if pinned {
                                IconName::PinOff
                            } else {
                                IconName::Pin
                            })
                            .toggled(pinned)
                            .accessibility_label(pin_label.clone())
                            .tooltip(pin_label)
                            .on_click(move |_, _, cx| {
                                let _ = pin.update(cx, |bar, cx| {
                                    bar.tasks_pinned = !bar.tasks_pinned;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .id("status-task-rows")
                    .test_support()
                    .max_h(height)
                    .overflow_y_scroll()
                    .children(self.tasks.iter().map(|task| active_row(task, cx)))
                    .when(!self.recent.is_empty(), |list| {
                        list.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .when(!self.tasks.is_empty(), |header| {
                                    header.border_t_1().border_color(cx.theme().border)
                                })
                                .h(compact::rem(28.))
                                .px(compact::rem(10.))
                                .text_size(compact::rem(compact::CAPTION))
                                .text_color(cx.theme().muted_foreground)
                                .child(t!("status.recent_tasks").into_owned())
                                .child(
                                    compact::button(Button::new("status-tasks-clear"))
                                        .ghost()
                                        .label(t!("status.clear_recent_tasks"))
                                        .on_click(move |_, _, cx| {
                                            let _ = clear.update(cx, |bar, cx| {
                                                bar.recent.clear();
                                                if bar.tasks.is_empty() {
                                                    bar.close_tasks(cx);
                                                }
                                                cx.notify();
                                            });
                                        }),
                                ),
                        )
                        .children(self.recent.iter().map(|task| finished_row(task, cx)))
                    }),
            )
    }
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn active_row(task: &TaskActivity, cx: &App) -> impl IntoElement {
    let (name, detail, tooltip) = match &task.source {
        Some(path) => (
            filename(path),
            Some(task.detail()),
            path.display().to_string(),
        ),
        None => (
            task.operation.text().into_owned(),
            task.phase_label(),
            task.detail(),
        ),
    };
    let percent = task.state().percentage();
    div()
        .id(SharedString::from(format!("status-task-{}", task.id)))
        .test_support()
        .flex()
        .flex_col()
        .gap(compact::rem(3.))
        .px(compact::rem(10.))
        .py(compact::rem(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(compact::rem(6.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone()),
                )
                .when_some(percent, |row, value| {
                    row.child(
                        div()
                            .text_size(compact::rem(compact::CAPTION))
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{value:.0}%")),
                    )
                })
                .when_some(task.cancel.clone(), |row, cancel| {
                    let label = t!("status.cancel_task");
                    row.child(
                        compact::button(Button::new("status-task-cancel"))
                            .ghost()
                            .icon(IconName::Close)
                            .disabled(task.state() == TaskState::Cancelling)
                            .tooltip(label.clone())
                            .accessibility_label(format!("{label} · {name}"))
                            .on_click(move |_, _, _| cancel()),
                    )
                }),
        )
        .when_some(detail, |row, detail| {
            row.child(
                div()
                    .truncate()
                    .text_size(compact::rem(compact::CAPTION))
                    .text_color(cx.theme().muted_foreground)
                    .child(detail),
            )
        })
        .when_some(percent, |row, value| {
            row.child(
                Progress::new(SharedString::from(format!(
                    "status-task-progress-{}",
                    task.id
                )))
                .xsmall()
                .value(value),
            )
        })
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
}

fn finished_row(task: &FinishedTask, cx: &App) -> impl IntoElement {
    let (key, color) = match task.outcome {
        TaskOutcome::Completed => ("status.task_completed", cx.theme().muted_foreground),
        TaskOutcome::Cancelled => ("status.task_cancelled", cx.theme().muted_foreground),
        TaskOutcome::Failed => ("status.task_failed", cx.theme().danger),
    };
    let operation = task.operation.text();
    let (name, details) = match &task.source {
        Some(path) => (filename(path), format!("{operation}\n{}", path.display())),
        None => (operation.clone().into_owned(), operation.into_owned()),
    };
    div()
        .id(SharedString::from(format!(
            "status-task-result-{}",
            task.id
        )))
        .test_support()
        .flex()
        .items_center()
        .gap(compact::rem(8.))
        .px(compact::rem(10.))
        .h(compact::rem(25.))
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(
            div()
                .text_size(compact::rem(compact::CAPTION))
                .text_color(color)
                .child(t!(key).into_owned()),
        )
        .tooltip(move |window, cx| Tooltip::new(details.clone()).build(window, cx))
}
