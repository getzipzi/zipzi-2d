//! Pointer observation updates native menu context without moving keyboard focus.
use super::*;
use gpui_kit::component::WindowExt;

impl EditorView {
    pub(crate) fn pointer_observer(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let inside = self.input_router.inside.clone();
        let menu_target = self.input_router.menu_target.clone();
        let owner = cx.weak_entity();
        let regions = self.resolved_regions(window, cx);
        let brush =
            self.editor.active_tool().uses_brush() && !self.editor.manual_active() && !self.modal;
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let entered = inside.clone();
                let regions = regions.clone();
                let menu_target = menu_target.clone();
                let owner = owner.clone();
                let hovered = move |window: &Window| {
                    regions
                        .iter()
                        .find(|(_, region)| region.hovered(window))
                        .map(|(target, _)| target.local)
                };
                // This frame's region hitboxes become queryable after paint.
                if brush || cx.cursor_hide_mode() == CursorHideMode::Never {
                    let hovered = hovered.clone();
                    window.defer(cx, move |window, cx| {
                        update_cursor_hide_mode(brush, hovered(window), window, cx);
                    });
                }
                let update_menu_target = Rc::new(move |window: &mut Window, cx: &mut App| {
                    entered.set(true);
                    let target = hovered(window);
                    update_cursor_hide_mode(brush, target, window, cx);
                    if let Some(target) = target {
                        if menu_target.replace(Some(target)) != Some(target) {
                            let owner = owner.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    let modal = view.modal || window.has_active_dialog(cx);
                                    view.refresh_menus(modal, window, cx);
                                });
                            });
                        }
                    }
                });
                let moving = update_menu_target.clone();
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        moving(window, cx);
                    }
                });
                window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        update_menu_target(window, cx);
                    }
                });
                let exited = inside.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        exited.set(false);
                        update_cursor_hide_mode(brush, None, window, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }
}

// Brush shortcuts keep their native cursor over the canvas. Text input retains the typing policy.
fn update_cursor_hide_mode(
    brush: bool,
    target: Option<LocalTarget>,
    window: &mut Window,
    cx: &mut App,
) {
    if !window.is_window_active() {
        return;
    }
    let canvas = matches!(target, Some(LocalTarget::Viewport(binding))
        if binding.kind == zipzi_editor_core::ViewportKind::Modeling);
    let keep_visible =
        brush && canvas && !window.has_active_dialog(cx) && !window.has_focused_input(cx);
    cx.set_cursor_hide_mode(if keep_visible {
        CursorHideMode::Never
    } else {
        CursorHideMode::default()
    });
}
