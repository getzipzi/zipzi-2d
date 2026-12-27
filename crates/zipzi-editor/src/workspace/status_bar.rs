use crate::{EditorView, status::Problems, t, ui::compact};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::{prelude::*, *};

mod task_activity;
pub(crate) use task_activity::TaskOutcome;
use task_activity::{FinishedTask, TaskActivity};
mod task_list;

const STATUS_LINE_HEIGHT: f32 = compact::CAPTION * 1.5;

#[derive(Clone, Debug, PartialEq, Eq)]
struct StatusBarState {
    error: Option<String>,
    message: String,
    locale: String,
}

pub struct StatusBar {
    owner: WeakEntity<EditorView>,
    state: Option<StatusBarState>,
    tasks: Vec<TaskActivity>,
    recent: std::collections::VecDeque<FinishedTask>,
    tasks_open: bool,
    tasks_pinned: bool,
    pub(crate) problems: Entity<Problems>,
    #[cfg(any(test, feature = "test-support"))]
    renders: u64,
    _observe: Subscription,
}

impl StatusBar {
    pub fn new(owner: WeakEntity<EditorView>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let upgraded = owner.upgrade().unwrap();
            Self {
                _observe: cx.observe(&upgraded, |this: &mut Self, owner, cx| {
                    let next = snapshot_state(owner.read(cx));
                    this.apply_snapshot(next, cx);
                }),
                owner,
                state: None,
                tasks: Vec::new(),
                recent: Default::default(),
                tasks_open: false,
                tasks_pinned: false,
                problems: Problems::new(cx.weak_entity(), cx),
                #[cfg(any(test, feature = "test-support"))]
                renders: 0,
            }
        })
    }

    pub(crate) fn sync(entity: &Entity<Self>, view: &EditorView, cx: &mut App) {
        let next = snapshot_state(view);
        if entity.read(cx).state.as_ref() != Some(&next) {
            entity.update(cx, |this, cx| {
                this.state = Some(next);
                cx.notify();
            });
        }
    }

    pub(crate) fn sync_owner(owner: &Entity<EditorView>, cx: &mut App) {
        let (entity, next) = {
            let view = owner.read(cx);
            (view.feedback.bar.clone(), snapshot_state(view))
        };
        if entity.read(cx).state.as_ref() != Some(&next) {
            entity.update(cx, |this, cx| {
                this.state = Some(next);
                cx.notify();
            });
        }
    }

    fn apply_snapshot(&mut self, next: StatusBarState, cx: &mut Context<Self>) {
        if self.state.as_ref() != Some(&next) {
            self.state = Some(next);
            cx.notify();
        }
    }

    pub(crate) fn close_tasks(&mut self, cx: &mut Context<Self>) {
        if self.tasks_open {
            self.tasks_open = false;
            self.tasks_pinned = false;
            cx.notify();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    #[allow(dead_code)]
    pub(crate) fn renders(&self) -> u64 {
        self.renders
    }

    #[cfg(test)]
    pub(crate) fn displayed_message(&self) -> Option<(&str, bool)> {
        let state = self.state.as_ref()?;
        (!state.message.is_empty()).then_some((state.message.as_str(), state.error.is_some()))
    }
}

impl Render for StatusBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        #[cfg(any(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        let state = self
            .state
            .get_or_insert_with(|| snapshot_state(owner.read(cx)))
            .clone();
        let (document, fault) = {
            let view = owner.read(cx);
            (view.editor.active_id(), view.render_error())
        };
        self.problems.update(cx, |problems, cx| {
            problems.sync_renderer(document, fault, cx)
        });
        let task_space = if !self.tasks.is_empty() {
            task_list::TASK_TRIGGER_WIDTH + 4.
        } else if !self.recent.is_empty() {
            24.
        } else {
            0.
        };
        render_status_bar(
            &state,
            self.task_trigger(cx),
            self.problems.clone(),
            compact::rem(80. + task_space),
            cx,
        )
        .into_any_element()
    }
}

fn snapshot_state(view: &EditorView) -> StatusBarState {
    let error = view.feedback.error.clone().or_else(|| view.render_error());
    let interaction_message = view
        .editor
        .current_viewport_interaction()
        .and_then(|token| {
            if !view.modal && view.editor.canvas_keeps_bone_children() {
                return Some(t!("properties.keep_children").to_string());
            }
            (!view.modal
                && !view.editor.manual_active()
                && token.kind == zipzi_editor_core::ViewportInteractionKind::Modeling)
                .then(|| {
                    let overlay = view.editor.overlay_for_viewport(token.binding);
                    overlay.feedback.interaction_label.map(|mut label| {
                        if overlay.feedback.deformer_keep_children {
                            label = format!("{} · {label}", t!("properties.keep_children"));
                        }
                        if let Some(mode) = overlay.feedback.warp_bezier_mode {
                            let key = match mode {
                                zipzi_core::WarpBezierEditMode::Local => {
                                    "properties.warp_mode_local"
                                }
                                zipzi_core::WarpBezierEditMode::SmoothLocal => {
                                    "properties.warp_mode_smooth_local"
                                }
                                zipzi_core::WarpBezierEditMode::SmoothGlobal => {
                                    "properties.warp_mode_smooth_global"
                                }
                                zipzi_core::WarpBezierEditMode::PreserveStructure => {
                                    "properties.warp_mode_structure"
                                }
                            };
                            label = format!("{} · {label}", t!(key));
                        }
                        if overlay.feedback.warp_frame_adjusting {
                            format!("{} · {label}", t!("editor.warp_frame_adjust"))
                        } else {
                            match overlay.feedback.warp_transform_points {
                                Some(0) => {
                                    format!("{} · {label}", t!("properties.warp_target_whole"))
                                }
                                Some(count) => format!(
                                    "{} · {label}",
                                    t!("properties.warp_target_selection", count = count)
                                ),
                                None => label,
                            }
                        }
                    })
                })
                .flatten()
        });
    let manual_message = (!view.modal
        && view.editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling))
    .then(|| view.editor.manual_tool())
    .flatten()
    .and_then(|_| view.editor.canvas_notice())
    .map(|reason| crate::ui::manual_mesh::diagnostic(&reason));
    let message = error
        .clone()
        .or(manual_message)
        .or(interaction_message)
        .or_else(|| {
            (!view.modal)
                .then(|| {
                    crate::benchmark::parameter_overlay::capture(3, || {
                        view.editor.canvas_hover_hint()
                    })
                })
                .flatten()
        })
        .unwrap_or_else(|| view.feedback.message.clone());
    StatusBarState {
        error,
        message,
        locale: rust_i18n::locale().to_string(),
    }
}

fn render_status_bar(
    state: &StatusBarState,
    tasks: AnyElement,
    problems: Entity<Problems>,
    side_width: Rems,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let is_error = state.error.is_some();
    let content = div()
        .id("app-status-center")
        .test_support()
        .min_w_0()
        .flex()
        .items_center()
        .child(
            div()
                .id("app-status-message")
                .test_support()
                .h(compact::rem(STATUS_LINE_HEIGHT))
                .min_w_0()
                .flex()
                .items_center()
                .gap_1p5()
                .overflow_hidden()
                .text_color(if is_error {
                    theme.danger
                } else {
                    theme.muted_foreground
                })
                .when(is_error, |message| {
                    message.child(Icon::new(IconName::CircleAlert).small())
                })
                .child(div().min_w_0().truncate().child(state.message.clone())),
        );

    div()
        .id("app-status-bar")
        .test_support()
        .pt_0()
        .pb(compact::rem(
            (compact::STATUS_BAR - STATUS_LINE_HEIGHT) / 2.,
        ))
        .w_full()
        .flex_shrink_0()
        .bg(compact::workspace(cx))
        .flex()
        .items_center()
        .px(compact::chrome_inset(cx))
        .text_size(compact::rem(compact::CAPTION))
        .line_height(compact::rem(STATUS_LINE_HEIGHT))
        // Equal side lanes keep editing feedback centered as the side controls change.
        .child(div().flex_1().min_w(side_width))
        .child(content)
        .child(
            div()
                .flex_1()
                .min_w(side_width)
                .flex()
                .justify_end()
                .gap(compact::rem(4.))
                .child(tasks)
                .child(problems),
        )
}
