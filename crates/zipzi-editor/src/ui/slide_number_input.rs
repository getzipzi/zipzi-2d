use super::compact;
use gpui_kit::base::{NumberInput, StepAction, step_value};
use gpui_kit::component::{
    ActiveTheme, Sizable,
    input::{Input, InputState},
};
use gpui_kit::{prelude::*, *};

const DRAG_THRESHOLD: f32 = 3.;
const PIXELS_PER_STEP: f64 = 8.;

/// Shorten a valid decimal for display, leaving its editable buffer untouched.
fn resting_text(raw: &str) -> Option<String> {
    if !raw.contains(['e', 'E'])
        && !raw
            .split_once('.')
            .is_some_and(|(_, digits)| digits.len() > 1)
    {
        return None;
    }
    let value = raw.parse::<f64>().ok().filter(|v| v.is_finite())?;
    let expanded;
    let raw = if raw.contains(['e', 'E']) {
        expanded = value.to_string();
        &expanded
    } else {
        raw
    };
    let (whole, fraction) = raw.split_once('.').unwrap_or((raw, ""));
    let digit = fraction.chars().next().unwrap_or('0');
    let whole = match whole {
        "" => "0",
        "-" => "-0",
        whole => whole,
    };
    Some(if whole == "-0" && digit == '0' {
        "0.0".into()
    } else {
        format!("{whole}.{digit}")
    })
}

fn exact_number_text(value: f64) -> String {
    let narrow = value as f32;
    if f64::from(narrow) == value {
        narrow.to_string()
    } else {
        value.to_string()
    }
}

pub(crate) fn format_one_decimal(value: f64) -> String {
    let raw = exact_number_text(value);
    resting_text(&raw).unwrap_or_else(|| {
        if raw.contains('.') {
            raw
        } else if raw == "-0" {
            "0.0".into()
        } else {
            format!("{raw}.0")
        }
    })
}

/// Use the real input and its full-precision text while focused. The resting
/// readout shares its focus handle so tab, pointer and accessibility can enter it.
#[derive(gpui_kit::IntoElement)]
struct NumberTextInput {
    full_precision: bool,
    input: Entity<InputState>,
    preview_text: Option<SharedString>,
    id: ElementId,
    label: SharedString,
    suffix: Option<SharedString>,
    disabled: bool,
    xsmall: bool,
}

impl RenderOnce for NumberTextInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.input.read(cx).focus_handle(cx);
        let raw = self.input.read(cx).value();
        let readout = if self.disabled || !focus.is_focused(window) {
            self.preview_text.or_else(|| {
                if self.full_precision {
                    None
                } else {
                    resting_text(&raw).map(SharedString::from)
                }
            })
        } else {
            None
        };
        if !self.disabled
            && let Some(text) = &readout
        {
            // The compact readout still uses the editor's focus handle.
            // Re-enable the underlying state when leaving the disabled Input.
            if self.input.read(cx).presentation().is_disabled() {
                self.input
                    .update(cx, |state, cx| state.set_disabled(false, cx));
            }
            let theme = cx.theme();
            let input = self.input.clone();
            let focus_input = move |window: &mut Window, cx: &mut App| {
                input.update(cx, |state, cx| {
                    state.focus(window, cx);
                    state.select_all(window, cx);
                });
            };
            return div()
                .id(self.id)
                .test_support()
                .track_focus(&focus)
                .role(Role::TextInput)
                .aria_label(self.label)
                .aria_value(text.clone())
                .w_full()
                .h(compact::rem(compact::NUMBER_CONTROL))
                .flex()
                .items_center()
                .justify_end()
                .px(compact::rem(4.))
                .gap(compact::rem(4.))
                .bg(theme.input_background())
                .rounded(compact::rem(compact::RADIUS))
                .border_1()
                .border_color(theme.input)
                .text_size(compact::rem(compact::BODY))
                .font_family(".AppleSystemUIFontMonospaced")
                .text_color(theme.foreground)
                .overflow_hidden()
                .child(text.clone())
                .children(self.suffix)
                .on_mouse_down(MouseButton::Left, {
                    let click = focus_input.clone();
                    move |_, window, cx| click(window, cx)
                })
                .on_a11y_action(AccessibleAction::Focus, move |_, window, cx| {
                    focus_input(window, cx)
                })
                .on_a11y_action(AccessibleAction::SetValue, move |data, window, cx| {
                    if let Some(gpui_kit::accesskit::ActionData::Value(value)) = data {
                        self.input.update(cx, |input, cx| {
                            input.focus(window, cx);
                            input.replace_all(value.to_string(), window, cx);
                        });
                    }
                })
                .into_any_element();
        }
        compact::input(Input::new(&self.input))
            .id(self.id)
            .when(self.xsmall, |input| input.xsmall())
            .map(|input| Styled::h(input, compact::rem(compact::NUMBER_CONTROL)))
            .line_height(compact::rem(14.))
            .text_align(TextAlign::Right)
            .font_family(".AppleSystemUIFontMonospaced")
            .when_some(self.suffix, |input, suffix| input.suffix(suffix))
            .disabled(self.disabled)
            .when(self.disabled, |input| input.role(Role::SpinButton))
            .when_some(readout, |input, text| input.disabled_display_text(text))
            .aria_label(self.label)
            .into_any_element()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct SlideNumberOptions {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// Full min-to-max distance in logical pixels. None uses `step` per 8px.
    pub drag_distance: Option<f64>,
    pub disabled: bool,
}

impl SlideNumberOptions {
    fn slide_scale(self) -> (f64, f64) {
        match self.drag_distance {
            Some(distance) if distance.is_finite() && distance > 0. && self.min < self.max => {
                ((self.max - self.min) / distance, 1.)
            }
            _ => (self.step, PIXELS_PER_STEP),
        }
    }
}

/// Values are controlled by the caller, including restoration on Escape.
pub(crate) struct SlideNumberChange(pub f64);

/// Explicit ownership boundaries for callers that preview document candidates.
pub(crate) enum SlideNumberGesture {
    Begin,
    End,
    Cancel,
}

struct Drag {
    last_x: Pixels,
    original: f64,
    anchor: f64,
    step: f64,
    value: f64,
    sliding: bool,
    _pointer_capture: Option<Subscription>,
}

enum SlideMotion {
    Absolute(Pixels),
    Relative(Pixels),
}

/// The parameter panel's compact number editor, with relative horizontal scrubbing.
/// A click enters text editing; an already focused editor keeps text selection.
pub(crate) struct SlideNumberInput {
    input: Entity<InputState>,
    label: SharedString,
    suffix: Option<SharedString>,
    options: SlideNumberOptions,
    focus: FocusHandle,
    drag: Option<Drag>,
    integer: bool,
    snap_to_step: bool,
    write_text_on_release: bool,
    readout_format: Option<fn(f64) -> String>,
    preview_text: Option<SharedString>,
    xsmall: bool,
    #[cfg(feature = "benchmark")]
    ignore_mouse_move: Option<fn() -> bool>,
    _observe: Subscription,
    _activation: Subscription,
}

impl EventEmitter<SlideNumberChange> for SlideNumberInput {}
impl EventEmitter<SlideNumberGesture> for SlideNumberInput {}

impl SlideNumberInput {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn benchmark_value(&self) -> f64 {
        self.options.value
    }

    pub fn new(
        input: Entity<InputState>,
        label: impl Into<SharedString>,
        options: SlideNumberOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input_focus = input.read(cx).focus_handle(cx);
        cx.on_focus(&input_focus, window, |_, _, cx| cx.notify())
            .detach();
        cx.on_blur(&input_focus, window, |_, _, cx| cx.notify())
            .detach();
        Self {
            _observe: cx.observe(&input, |_, _, cx| cx.notify()),
            _activation: cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                if !window.is_window_active() && this.drag.take().is_some() {
                    cx.emit(SlideNumberGesture::Cancel);
                    cx.notify();
                }
            }),
            input,
            label: label.into(),
            suffix: None,
            options,
            focus: cx.focus_handle().tab_stop(false),
            drag: None,
            integer: false,
            snap_to_step: false,
            write_text_on_release: false,
            readout_format: None,
            preview_text: None,
            xsmall: false,
            #[cfg(feature = "benchmark")]
            ignore_mouse_move: None,
        }
    }

    fn draft_number(input: &Entity<InputState>, cx: &App) -> f64 {
        input
            .read(cx)
            .value()
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(0.)
    }

    /// Bind a dialog field to its existing text draft and validation callbacks.
    pub fn text_field(
        input: &Entity<InputState>,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        bounds: std::ops::RangeInclusive<f64>,
        step: f64,
        disabled: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let label = label.into();
        let options = SlideNumberOptions {
            value: Self::draft_number(input, cx),
            min: *bounds.start(),
            max: *bounds.end(),
            step,
            drag_distance: None,
            disabled,
        };
        let control =
            window.use_keyed_state(("slide-field", input.entity_id()), cx, |window, cx| {
                Self::new(input.clone(), label.clone(), options, window, cx).bind_text(window, cx)
            });
        control.update(cx, |control, cx| control.configure(label, options, cx));
        div()
            .id(id)
            .test_support()
            .w_full()
            .child(control)
            .into_any_element()
    }

    /// Keep the draft intact through a drag and publish its final value on release.
    pub fn bind_text(mut self, window: &mut Window, cx: &mut App) -> Self {
        // These forms validate their own drafts, including incomplete values and exponents.
        self.input.update(cx, |input, cx| {
            input.set_mask_pattern(gpui_kit::base::input::MaskPattern::None, window, cx)
        });
        self.write_text_on_release = true;
        self.snap_to_step = true;
        self
    }

    pub fn suffix(mut self, suffix: impl Into<SharedString>) -> Self {
        self.suffix = Some(suffix.into());
        self
    }

    /// Format the resting and sliding readout without changing the editable text.
    pub fn readout_format(mut self, format: fn(f64) -> String) -> Self {
        self.readout_format = Some(format);
        self
    }

    pub fn xsmall(mut self) -> Self {
        self.xsmall = true;
        self
    }

    pub fn set_suffix(&mut self, suffix: Option<SharedString>, cx: &mut Context<Self>) {
        if self.suffix != suffix {
            self.suffix = suffix;
            cx.notify();
        }
    }

    /// Keep fractional drag movement, but emit and display only truncated integers.
    pub fn truncate_to_integer(mut self) -> Self {
        self.integer = true;
        self
    }

    /// Honor the configured drag and keyboard increments, including Shift for fine adjustment.
    pub fn snap_to_step(mut self) -> Self {
        self.snap_to_step = true;
        self
    }

    fn drag_scale(&self, shift: bool) -> (f64, f64) {
        let (step, distance) = self.options.slide_scale();
        let step = step * if shift { 0.1 } else { 1. };
        let step = if self.snap_to_step && self.integer {
            step.max(1.)
        } else {
            step
        };
        (step, distance)
    }

    fn step_keyboard(
        &mut self,
        action: StepAction,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.disabled {
            return;
        }
        let text = self.input.read(cx).value();
        let Some(text) = step_value(
            &text,
            action,
            self.drag_scale(shift).0,
            Some(self.options.min),
            Some(self.options.max),
        ) else {
            return;
        };
        let Ok(value) = text.parse::<f64>() else {
            return;
        };
        let value = if self.integer { value.trunc() } else { value };
        if value != self.options.value {
            self.options.value = value;
            if self.write_text_on_release {
                self.input.update(cx, |input, cx| {
                    input.replace_all(value.to_string(), window, cx)
                });
            }
            cx.emit(SlideNumberChange(value));
            cx.notify();
        }
    }

    /// Don't shorten custom readouts again or hide fine-step edits in text fields.
    fn full_precision(&self) -> bool {
        self.readout_format.is_some() || (self.write_text_on_release && self.options.step < 0.1)
    }

    fn sliding_text(&self, value: f64) -> String {
        if self.integer {
            value.trunc().to_string()
        } else if let Some(format) = self.readout_format {
            format(value)
        } else if self.full_precision() {
            value.to_string()
        } else {
            format_one_decimal(value)
        }
    }

    pub fn configure(
        &mut self,
        label: impl Into<SharedString>,
        mut options: SlideNumberOptions,
        cx: &mut Context<Self>,
    ) {
        let label = label.into();
        if self.write_text_on_release && self.is_sliding() && !options.disabled {
            options.value = self.options.value;
        }
        if self.options != options || self.label != label {
            // The caller may round the emitted f64 to its stored f32. Updating
            // that authoritative value must not schedule another frame when
            // the text already on screen is identical.
            let repaint = self.label != label
                || self.options.disabled != options.disabled
                || ((self.is_sliding() || self.readout_format.is_some())
                    && self.sliding_text(self.options.value) != self.sliding_text(options.value));
            // Caller feedback may be rounded or scaled. The pointer gesture
            // owns its accumulator and snap anchor: rebasing either here would
            // discard sub-step movement whenever the formatted feedback differs.
            self.options = options;
            self.label = label;
            if options.disabled {
                if self.drag.take().is_some() {
                    cx.emit(SlideNumberGesture::Cancel);
                }
            }
            if repaint {
                cx.notify();
            }
        }
    }

    /// Present somebody else's candidate without writing to the editable text buffer.
    pub fn set_preview_text(&mut self, text: Option<SharedString>, cx: &mut Context<Self>) {
        if self.preview_text != text {
            self.preview_text = text;
            cx.notify();
        }
    }

    pub(crate) fn is_sliding(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.sliding)
    }

    #[cfg(feature = "benchmark")]
    /// Isolate injected drags from unrelated native hover moves in benchmarks.
    pub(crate) fn ignore_mouse_moves_when(&mut self, predicate: Option<fn() -> bool>) {
        self.ignore_mouse_move = predicate;
    }

    /// Stop an owning transaction without emitting a new numeric edit.
    pub(crate) fn reset_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    fn begin(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left
            || self.options.disabled
            || self.input.read(cx).focus_handle(cx).is_focused(window)
            || !self.options.value.is_finite()
            || !self.options.step.is_finite()
            || self.options.step <= 0.
            || self.options.min > self.options.max
        {
            return;
        }
        if self.write_text_on_release {
            self.options.value = Self::draft_number(&self.input, cx);
        }
        self.drag = Some(Drag {
            last_x: event.position.x,
            original: self.options.value,
            anchor: self.options.value,
            step: self.drag_scale(event.modifiers.shift).0,
            value: self.options.value,
            sliding: false,
            _pointer_capture: None,
        });
        window.focus(&self.focus, cx);
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn move_drag(
        &mut self,
        motion: SlideMotion,
        pressed_button: Option<MouseButton>,
        shift: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        #[cfg(feature = "benchmark")]
        if self.ignore_mouse_move.is_some_and(|ignore| ignore()) {
            return false;
        }
        let (step, pixels_per_step) = self.drag_scale(shift);
        let Some(drag) = &mut self.drag else {
            return false;
        };
        if self.options.disabled || pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            cx.emit(SlideNumberGesture::Cancel);
            cx.notify();
            return false;
        }
        let started = !drag.sliding;
        let delta = match motion {
            SlideMotion::Absolute(x) => {
                let delta = x - drag.last_x;
                if started && delta.abs() < px(DRAG_THRESHOLD) {
                    return true;
                }
                drag.last_x = x;
                delta
            }
            SlideMotion::Relative(_) if started => return false,
            SlideMotion::Relative(delta) => delta,
        };
        if started {
            drag.sliding = true;
            drag._pointer_capture = window.capture_relative_pointer();
        }
        if step != drag.step {
            // Changing precision starts at the current value rather than
            // snapping back to the previous step's grid.
            drag.anchor = self.options.value;
            drag.value = self.options.value;
            drag.step = step;
        }
        // Clamp the accumulator too, so reversing at a limit responds immediately.
        drag.value = (drag.value + f64::from(delta.as_f32()) / pixels_per_step * step)
            .clamp(self.options.min, self.options.max);
        if drag.value == self.options.min || drag.value == self.options.max {
            drag.anchor = drag.value;
        }
        let value = if self.snap_to_step || !self.integer {
            snap_value(
                drag.value,
                drag.anchor,
                step,
                self.options.min,
                self.options.max,
            )
        } else {
            drag.value
        };
        let value = if self.integer { value.trunc() } else { value };
        let changed = value != self.options.value;
        let repaint = started
            || (changed && self.sliding_text(self.options.value) != self.sliding_text(value));
        if started {
            cx.emit(SlideNumberGesture::Begin);
        }
        if changed {
            self.options.value = value;
            cx.emit(SlideNumberChange(value));
        }
        if repaint {
            cx.notify();
        }
        true
    }

    fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        if !drag.sliding && !self.options.disabled {
            self.input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        if drag.sliding {
            if self.write_text_on_release && self.options.value != drag.original {
                self.input.update(cx, |input, cx| {
                    input.replace_all(self.options.value.to_string(), window, cx)
                });
            }
            cx.emit(SlideNumberGesture::End);
        }
        cx.notify();
        true
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.drag.take() {
            if drag.sliding && self.options.value != drag.original {
                self.options.value = drag.original;
                cx.emit(SlideNumberChange(drag.original));
            }
            cx.emit(SlideNumberGesture::Cancel);
            cx.notify();
        }
    }
}

fn snap_value(value: f64, origin: f64, step: f64, min: f64, max: f64) -> f64 {
    // Preserve endpoints even when they are not multiples of the step.
    if value <= min || value >= max {
        return value.clamp(min, max);
    }
    let snapped = (origin + ((value - origin) / step).round() * step).clamp(min, max);
    // Avoid exposing binary arithmetic noise in the text editor.
    format!("{snapped:.12}")
        .parse::<f64>()
        .unwrap_or(snapped)
        .clamp(min, max)
}

impl Render for SlideNumberInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.input.read(cx).focus_handle(cx).is_focused(window);
        let disabled = self.options.disabled;
        let sliding = self.drag.as_ref().is_some_and(|drag| drag.sliding);
        let theme = cx.theme().clone();
        let entity = cx.entity().downgrade();
        div()
            .id("slide-number-input")
            .test_support()
            .relative()
            .w_full()
            .h(compact::rem(compact::NUMBER_CONTROL))
            .track_focus(&self.focus)
            .capture_any_mouse_down(cx.listener(Self::begin))
            .on_action(
                cx.listener(|this, _: &gpui_kit::component::dialog::Cancel, _, cx| {
                    if this.drag.is_some() {
                        this.cancel(cx);
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.drag.is_some() {
                    this.cancel(cx);
                    cx.stop_propagation();
                }
            }))
            .when(self.snap_to_step, |element| {
                element
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::base::input::MoveUp, window, cx| {
                            this.step_keyboard(
                                StepAction::Increment,
                                window.modifiers().shift,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::base::input::MoveDown, window, cx| {
                            this.step_keyboard(
                                StepAction::Decrement,
                                window.modifiers().shift,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::base::Increment, window, cx| {
                            this.step_keyboard(
                                StepAction::Increment,
                                window.modifiers().shift,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::base::Decrement, window, cx| {
                            this.step_keyboard(
                                StepAction::Decrement,
                                window.modifiers().shift,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::base::actions::SelectUp, window, cx| {
                            this.step_keyboard(StepAction::Increment, true, window, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::base::actions::SelectDown, window, cx| {
                            this.step_keyboard(StepAction::Decrement, true, window, cx);
                            cx.stop_propagation();
                        },
                    ))
            })
            // The drag surface replaces the editor: its translucent background
            // cannot hide the editor's text underneath it.
            .when(!sliding, |element| {
                let input = NumberTextInput {
                    full_precision: self.full_precision(),
                    input: self.input.clone(),
                    preview_text: self.preview_text.clone().or_else(|| {
                        if editing && !disabled {
                            return None;
                        }
                        let format = self.readout_format?;
                        let text = format(self.options.value);
                        (self.input.read(cx).value().as_ref() != text).then(|| text.into())
                    }),
                    id: ("input", self.input.entity_id()).into(),
                    label: self.label.clone(),
                    suffix: self.suffix.clone(),
                    disabled,
                    xsmall: self.xsmall,
                };
                if disabled {
                    // NumberInput registers the editable focus handle as a tab stop.
                    element.child(input)
                } else {
                    element.child(
                        NumberInput::new(&self.input)
                            .w_full()
                            .h_full()
                            // The drag surface replaces the step buttons. Keep
                            // keyboard stepping without laying out hidden buttons.
                            .stepper(false)
                            .input(input),
                    )
                }
            })
            .when(!editing, |element| {
                element.child(
                    div()
                        .id("slide-number-surface")
                        .test_support()
                        .absolute()
                        .inset_0()
                        // The caller controls drag formatting separately from precision.
                        .when(sliding, |surface| {
                            let text = SharedString::from(self.sliding_text(self.options.value));
                            surface
                                .aria_value(text.clone())
                                .bg(theme.input_background())
                                .rounded(compact::rem(compact::RADIUS))
                                .border_1()
                                .border_color(theme.ring)
                                .px(compact::rem(4.))
                                .flex()
                                .items_center()
                                .justify_end()
                                .text_size(compact::rem(compact::BODY))
                                .font_family(".AppleSystemUIFontMonospaced")
                                .text_color(theme.foreground)
                                .overflow_hidden()
                                .child(text)
                                .when_some(self.suffix.clone(), |surface, suffix| {
                                    surface.gap(px(4.)).pr(px(8.)).child(suffix)
                                })
                        })
                        .cursor(if disabled {
                            CursorStyle::Arrow
                        } else {
                            CursorStyle::ResizeLeftRight
                        }),
                )
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let moving = entity.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture
                                && moving
                                    .update(cx, |this, cx| {
                                        this.move_drag(
                                            SlideMotion::Absolute(event.position.x),
                                            event.pressed_button,
                                            event.modifiers.shift,
                                            window,
                                            cx,
                                        )
                                    })
                                    .unwrap_or(false)
                            {
                                cx.stop_propagation();
                            }
                        });
                        let moving = entity.clone();
                        window.on_mouse_event(
                            move |event: &RelativeMouseMoveEvent, phase, window, cx| {
                                if phase == DispatchPhase::Capture
                                    && moving
                                        .update(cx, |this, cx| {
                                            this.move_drag(
                                                SlideMotion::Relative(event.delta.x),
                                                event.pressed_button,
                                                event.modifiers.shift,
                                                window,
                                                cx,
                                            )
                                        })
                                        .unwrap_or(false)
                                {
                                    cx.stop_propagation();
                                }
                            },
                        );
                        let releasing = entity.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture
                                && event.button == MouseButton::Left
                                && releasing
                                    .update(cx, |this, cx| this.release(window, cx))
                                    .unwrap_or(false)
                            {
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}
