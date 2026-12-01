//! Key repeats update one property preview. Only its initiating key may publish it.
use super::*;
use zipzi_editor_core::{DrawOrderNudge, PanelKind};

pub(crate) struct HeldDrawOrder {
    key: String,
    pub nudge: DrawOrderNudge,
    focus: Option<FocusHandle>,
    _blur: Option<Subscription>,
}

/// Both native backends may fold Shift into a punctuation character. A keypad
/// '+' produces the same character without Shift; retain the physical modifier.
pub(super) fn priority_keystroke(stroke: &Keystroke, physical_shift: bool) -> Keystroke {
    let mut key = stroke.clone();
    let m = key.modifiers;
    if m.alt || m.control || m.platform || m.function {
        return key;
    }
    let shift = physical_shift || m.shift;
    let symbol = match key.key.as_str() {
        "=" | "+" => {
            if shift {
                "+"
            } else {
                "="
            }
        }
        "-" | "_" => {
            if shift {
                "_"
            } else {
                "-"
            }
        }
        _ => return key,
    };
    key.key = symbol.into();
    key.key_char = None;
    key.modifiers.shift = false;
    key
}

fn release_key(key: &str) -> &str {
    match key {
        "+" => "=",
        "_" => "-",
        key => key,
    }
}

impl EditorView {
    fn refresh_draw_order_key(&mut self, cx: &mut Context<Self>) {
        self.refresh_modeling_preview(Ok(()), cx);
        if let Some(dock) = &self.dock {
            dock.notify_displayed(
                &[
                    PanelKind::DrawOrder,
                    PanelKind::Properties,
                    PanelKind::Keyforms,
                ],
                cx,
            );
        }
    }

    pub(super) fn press_draw_order_key(
        &mut self,
        event: &KeyDownEvent,
        step: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = release_key(&event.keystroke.key);
        if event.is_held {
            let Some(held) = &mut self.input_router.draw_order else {
                return;
            };
            if held.key != key {
                return;
            }
            match held.nudge.advance(&mut self.editor, step) {
                Ok(true) => self.refresh_draw_order_key(cx),
                Ok(false) => {}
                Err(error) => {
                    self.end_draw_order_key(false, cx);
                    self.set_edit_error(error.to_string(), cx);
                }
            }
            return;
        }
        self.end_draw_order_key(true, cx);
        if self
            .editor
            .document()
            .is_none_or(|doc| doc.has_pending_edit())
        {
            return;
        }
        match self.editor.begin_draw_order_nudge(step) {
            Ok(Some(nudge)) => {
                let focus = window.focused(cx);
                let blur = focus.as_ref().map(|handle| {
                    cx.on_blur(handle, window, |view, _, cx| {
                        view.end_draw_order_key(false, cx);
                    })
                });
                self.input_router.draw_order = Some(HeldDrawOrder {
                    key: key.to_owned(),
                    nudge,
                    focus,
                    _blur: blur,
                });
                self.refresh_draw_order_key(cx);
            }
            Ok(None) => {}
            Err(error) => self.set_edit_error(error.to_string(), cx),
        }
    }

    pub(crate) fn release_draw_order_key(
        &mut self,
        key: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(held) = &self.input_router.draw_order
            && held.key == release_key(key)
        {
            let still_focused = held.focus == window.focused(cx);
            self.end_draw_order_key(still_focused, cx);
        }
    }

    pub(super) fn end_draw_order_key(&mut self, commit: bool, cx: &mut Context<Self>) {
        let Some(held) = self.input_router.draw_order.take() else {
            return;
        };
        let token = &held.nudge.token;
        if !self.editor.property_edit_owned(token) {
            return;
        }
        if commit {
            let result = self.editor.finish_property_edit(token);
            self.complete_edit(result, cx);
        } else {
            self.editor.cancel_property_edit(token);
            self.refresh_draw_order_key(cx);
        }
    }
}
