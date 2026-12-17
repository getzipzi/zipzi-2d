//! Interactive settings are shared by the selected parameter group.
use super::{
    calls::{Address, Field, confirm_operation},
    control_functions::grid_row,
    *,
};
use zipzi_core::{
    function::{AutoEyeBlinkDef, BreathDef},
    state::DocumentState,
};

#[derive(Clone, Copy)]
enum Setting {
    Target,
    Period,
    Center,
    Amplitude,
    Phase,
    Wait,
    Closing,
    Closed,
    Opening,
    ResetBreath,
    ResetBlink,
}

impl FunctionEditor {
    pub(super) fn auto_drive_row(
        &self,
        channels: &mut Channels,
        model: &DocumentState,
        at: &Address,
    ) {
        if !channels.inspector {
            return;
        }
        use Setting::*;
        let axis = &at.view.axis.id;
        let breath = model
            .breath_preview_parameters()
            .iter()
            .any(|id| id == axis);
        let blink = model
            .motion_effect("EyeBlink")
            .is_some_and(|e| e.all_members().any(|(_, id)| id == axis));
        let title = t!("timeline.auto_drive").into_owned();
        let mut row = grid_row(30.).gap_1();
        for is_blink in [false, true] {
            if is_blink && !blink {
                continue;
            }
            let (host, at) = (self.owner.clone(), at.clone());
            let caption = if is_blink {
                t!("properties.eye_blink_parameters")
            } else {
                t!("properties.breath_parameters")
            };
            let id = if is_blink {
                "auto-blink"
            } else {
                "auto-breath"
            };
            let doc = model.clone();
            row = row.child(
                compact::button(Button::new(id))
                    .label(caption)
                    .selected(if is_blink { blink } else { breath })
                    .dropdown_menu(move |menu, _, _| {
                        let state = doc.editor_state();
                        let preset = state.breath_preset.unwrap_or(BreathDef::STANDARD);
                        let timing = state.blink_timing.unwrap_or(AutoEyeBlinkDef::STANDARD);
                        let name = |id: &str| {
                            doc.parameter(id)
                                .map_or_else(|| id.to_owned(), |p| p.name.clone())
                        };
                        let desc = if is_blink {
                            doc.motion_effect("EyeBlink")
                                .unwrap()
                                .all_members()
                                .map(|(_, id)| name(id))
                                .collect::<Vec<_>>()
                                .join(", ")
                        } else {
                            doc.breath_preview_parameters()
                                .iter()
                                .map(|id| name(id))
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        let mut menu = compact::menu(menu);
                        let item = |key: &'static str,
                                    label: String,
                                    setting: Setting,
                                    value: Option<String>| {
                            let (host, at, desc) = (host.clone(), at.clone(), desc.clone());
                            let display = value
                                .as_ref()
                                .map_or_else(|| label.clone(), |v| format!("{label}   {v}"));
                            PopupMenuItem::element(move |_, _| {
                                div().id(key).test_support().child(display.clone())
                            })
                            .on_click(move |_, w, cx| {
                                let axis = at.view.axis.id.clone();
                                confirm_operation(
                                    host.clone(),
                                    at.clone(),
                                    label.clone(),
                                    desc.clone(),
                                    value.clone().map_or(Field::Immediate, Field::Name),
                                    move |doc, text| {
                                        let model = doc.skeletal_document();
                                        let state = model.editor_state();
                                        let (mut ids, mut b, mut e) = (
                                            state.breath_preview_parameters.clone(),
                                            state.breath_preset,
                                            state.blink_timing,
                                        );
                                        let text = text.trim();
                                        match setting {
                                            Target => {
                                                let mut targets =
                                                    model.breath_preview_parameters().to_vec();
                                                if targets.contains(&axis) {
                                                    targets.retain(|id| id != &axis)
                                                } else {
                                                    targets.push(axis.clone())
                                                }
                                                ids = Some(targets);
                                            }
                                            Period => {
                                                b.get_or_insert(preset).period = text.parse()?
                                            }
                                            Center => {
                                                b.get_or_insert(preset).center = text.parse()?
                                            }
                                            Amplitude => {
                                                b.get_or_insert(preset).amplitude = text.parse()?
                                            }
                                            Phase => {
                                                b.get_or_insert(preset).phase = text.parse()?
                                            }
                                            Wait => {
                                                e.get_or_insert(timing).max_wait = text.parse()?
                                            }
                                            Closing => {
                                                e.get_or_insert(timing).closing = text.parse()?
                                            }
                                            Closed => {
                                                e.get_or_insert(timing).closed = text.parse()?
                                            }
                                            Opening => {
                                                e.get_or_insert(timing).opening = text.parse()?
                                            }
                                            ResetBreath => b = None,
                                            ResetBlink => e = None,
                                        }
                                        doc.plan_interactive_preset(ids, b, e)
                                    },
                                    w,
                                    cx,
                                )
                            })
                        };
                        let reset = t!("timeline.auto_reset").into_owned();
                        if is_blink {
                            for (key, label, setting, n) in [
                                ("auto-wait", t!("timeline.auto_wait"), Wait, timing.max_wait),
                                (
                                    "auto-closing",
                                    t!("timeline.auto_closing"),
                                    Closing,
                                    timing.closing,
                                ),
                                (
                                    "auto-closed",
                                    t!("timeline.auto_closed"),
                                    Closed,
                                    timing.closed,
                                ),
                                (
                                    "auto-opening",
                                    t!("timeline.auto_opening"),
                                    Opening,
                                    timing.opening,
                                ),
                            ] {
                                menu = menu.item(item(
                                    key,
                                    label.into_owned(),
                                    setting,
                                    Some(n.to_string()),
                                ));
                            }
                            if state.blink_timing.is_some() {
                                menu = menu.item(item("auto-reset-blink", reset, ResetBlink, None))
                            }
                        } else {
                            menu = menu.item(
                                item("auto-target", at.view.axis.name.clone(), Target, None)
                                    .checked(breath),
                            );
                            for (key, label, setting, n) in [
                                (
                                    "auto-period",
                                    t!("timeline.auto_period"),
                                    Period,
                                    preset.period,
                                ),
                                (
                                    "auto-center",
                                    t!("timeline.auto_center"),
                                    Center,
                                    preset.center,
                                ),
                                (
                                    "auto-amplitude",
                                    t!("timeline.auto_amplitude"),
                                    Amplitude,
                                    preset.amplitude,
                                ),
                                ("auto-phase", t!("timeline.auto_phase"), Phase, preset.phase),
                            ] {
                                menu = menu.item(item(
                                    key,
                                    label.into_owned(),
                                    setting,
                                    Some(n.to_string()),
                                ));
                            }
                            if state.breath_preset.is_some() {
                                menu =
                                    menu.item(item("auto-reset-breath", reset, ResetBreath, None))
                            }
                        }
                        menu
                    }),
            );
        }
        channels.properties("auto-drive", &title, div().child(title.clone()), row);
    }
}
