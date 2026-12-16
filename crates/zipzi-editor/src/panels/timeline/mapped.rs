//! Motion outputs displayed against a character control. Double-click and
//! source writes resolve the same instance path as the playhead.
use super::{
    calls::{Address, Field, confirm, confirm_batch},
    control_functions::grid_row,
    *,
};
use gpui_kit::{base::StyledExt as _, component::Icon};
use zipzi_core::{
    function::{CHARACTER_INSTANCE, Domain, FunctionEdit},
    state::DocumentState,
};
use zipzi_editor_core::{MappedMotion, PanelKind, ParameterTimeline};

impl FunctionEditor {
    pub(super) fn mapping_menu(
        &self,
        model: &DocumentState,
        view: &ParameterTimeline,
        at: &Address,
    ) -> Option<AnyElement> {
        let choices = view.mapping_choices(model);
        if choices.is_empty() {
            return None;
        }
        let at = at.clone();
        let view = view.clone();
        let host = self.owner.clone();
        let Domain::Control(d) = view.context.axis.domain else {
            return None;
        };
        Some(
            action_button(Button::new("map-motion"), IconName::Film)
                .label(t!("timeline.call_map"))
                .dropdown_menu(move |m, _, _| {
                    let mut m = compact::menu(m);
                    for source in &choices {
                        for reverse in [false, true] {
                            let id = SharedString::from(match &source.control {
                                Some(parameter) => {
                                    format!("map-{}-{parameter}-{reverse}", source.clip)
                                }
                                None => format!("map-{}-{reverse}", source.clip),
                            });
                            let times = if reverse {
                                (source.duration, 0.)
                            } else {
                                (0., source.duration)
                            };
                            let caption = if reverse {
                                format!("{} · {}", source.name, t!("timeline.call_reverse"))
                            } else {
                                source.name.clone()
                            };
                            let label = caption.clone();
                            let desc = format!(
                                "{}  {} … {}  →  {} … {} s\n{}",
                                view.context.axis.name,
                                d.minimum,
                                d.maximum,
                                axis::number(times.0.into()),
                                axis::number(times.1.into()),
                                source.targets.join(", ")
                            );
                            let edits = view.mapping_edits(source, reverse);
                            let (at, host) = (at.clone(), host.clone());
                            m = m.item(
                                PopupMenuItem::element(move |_, _| {
                                    div().id(id.clone()).test_support().child(label.clone())
                                })
                                .on_click(move |_, w, cx| {
                                    let edits = edits.clone();
                                    confirm_batch(
                                        host.clone(),
                                        at.clone(),
                                        caption.clone(),
                                        desc.clone(),
                                        Field::Confirm,
                                        move |_| Ok(edits.clone()),
                                        w,
                                        cx,
                                    );
                                }),
                            );
                        }
                    }
                    m
                })
                .into_any_element(),
        )
    }

    pub(super) fn mapping_rows(
        &self,
        channels: &mut Channels,
        model: &DocumentState,
        at: &Address,
        m: MappedMotion,
        cx: &mut Context<Self>,
    ) {
        let host = self.owner.clone();
        let id = m.call.clone();
        let document = at.document;
        let at_open = at.clone();
        let enter = source_button(Button::new(SharedString::from(format!("map-open-{id}"))))
            .on_click(move |_, w, cx| {
                let _ = host.update(cx, |o, cx| {
                    if !at_open.valid(o) || !o.prepare_property_inputs(document, w, cx) {
                        return;
                    }

                    let r = o.editor.enter_mapped_motion(document, &id);
                    if r.is_ok() {
                        o.show_panel(PanelKind::AnimationTimeline, w, cx);
                    }
                    o.complete_edit(r, cx)
                });
            });
        let (pos, host, call, driver) = (
            at.clone(),
            self.owner.clone(),
            m.call.clone(),
            m.driver.clone(),
        );
        let title = format!("{}  ·  {}", m.source.name, t!("timeline.call_map_key"));
        let range = format!(
            "{} = {}    →    {}   0 … {} {}",
            at.view.axis.name,
            axis::number(at.at.into()),
            m.source.name,
            axis::number(m.source.duration.into()),
            t!("timeline.seconds_label")
        );
        let keyed = model
            .function_program()
            .and_then(|p| p.definition(&m.driver))
            .is_some_and(|d| match d {
                zipzi_core::function::FunctionDef::Curve(c) => {
                    function_curve::CurveSource::Local(c).has_key(at.at)
                }
                _ => false,
            });
        let sample = value_button(
            Button::new(SharedString::from(format!("map-argument-{call}"))),
            format!("{} s", axis::number(m.seconds.into())),
            keyed,
            cx,
        )
        .tooltip(t!("timeline.call_map_key"))
        .on_click(move |_, w, cx| {
            let (call, driver, axis) = (call.clone(), driver.clone(), pos.view.axis.id.clone());
            confirm(
                host.clone(),
                pos.clone(),
                title.clone(),
                range.clone(),
                Field::Number(m.seconds, 0., m.source.duration),
                move |s| {
                    Ok(FunctionEdit::ArgumentKey {
                        owner: CHARACTER_INSTANCE.into(),
                        call: call.clone(),
                        port: "time".into(),
                        axis: axis.clone(),
                        curve: driver.clone(),
                        create: false,
                        coordinate: pos.at,
                        value: s.parse()?,
                    })
                },
                w,
                cx,
            );
        });
        let (pos, host, call) = (at.clone(), self.owner.clone(), m.call.clone());
        let name = m.source.name.clone();
        let remove = compact::header_button(Button::new(SharedString::from(format!(
            "map-remove-{call}"
        ))))
        .ghost()
        .icon(IconName::Trash)
        .accessibility_label(t!("timeline.call_remove").into_owned())
        .tooltip(t!("timeline.call_remove"))
        .on_click(move |_, w, cx| {
            let call = call.clone();
            confirm(
                host.clone(),
                pos.clone(),
                t!("timeline.call_remove").into_owned(),
                name.clone(),
                Field::Confirm,
                move |_| {
                    Ok(FunctionEdit::RemoveCall {
                        owner: CHARACTER_INSTANCE.into(),
                        call: call.clone(),
                    })
                },
                w,
                cx,
            );
        });
        let owner = self.owner.clone();
        let address = at.clone();
        let call = m.call.clone();
        let label = div()
            .id(SharedString::from(format!("map-name-{call}")))
            .test_support()
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .child(
                Icon::new(IconName::Film)
                    .small()
                    .text_color(cx.theme().primary),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_semibold()
                    .child(m.source.name.clone()),
            )
            .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                if ev.click_count == 2 {
                    let _ = owner.update(cx, |o, cx| {
                        if !address.valid(o) || !o.prepare_property_inputs(document, w, cx) {
                            return;
                        }
                        let result = o.editor.enter_mapped_motion(document, &call);
                        o.complete_edit(result, cx);
                    });
                }
            });
        let mut row = grid_row(ROW).w_full().gap_1().child(label).child(sample);
        let actions = grid_row(ROW).w_full().gap_1().child(enter).child(remove);
        if let Some(program) = model.function_program()
            && let Some(zipzi_core::function::FunctionDef::Curve(curve)) =
                program.definition(&m.driver)
        {
            row = row.children(function_curve::tools(
                self.owner.clone(),
                at,
                &m.driver,
                curve,
                1.,
                true,
                cx,
            ));
            let expanded = self.view.mode == TimelineDisplayMode::Curves;
            let mut actions = Some(actions);
            let controls = div()
                .w_full()
                .flex()
                .flex_col()
                .child(row)
                .when(expanded, |d| d.children(actions.take()));
            channels.track(&m.source.name, controls, || {
                self.curve_track(
                    at,
                    &m.driver,
                    curve,
                    (0., m.source.duration),
                    program.caller_count(&m.driver) == 1,
                    None,
                    &self.view,
                    cx,
                )
            });
            if let Some(actions) = actions {
                channels.push(&m.source.name, ROW, actions);
            }
        } else {
            channels.properties(&m.call, &m.source.name, row, actions);
        }
    }
}
