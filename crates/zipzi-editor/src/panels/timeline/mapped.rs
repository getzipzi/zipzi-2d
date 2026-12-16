//! Motion outputs displayed against a character control. Double-click and
//! source writes resolve the same instance path as the playhead.
use super::{
    calls::{Address, Field, confirm, confirm_batch},
    control_functions::grid_row,
    *,
};
use zipzi_core::{
    function::{CHARACTER_INSTANCE, Domain, FunctionEdit},
    state::DocumentState,
};
use zipzi_editor_core::{MappedMotion, PanelKind, ParameterTimeline};

impl Timeline {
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
            compact::header_button(Button::new("map-motion"))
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
        model: &DocumentState,
        at: &Address,
        m: MappedMotion,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let host = self.owner.clone();
        let id = m.call.clone();
        let document = at.document;
        let at_open = at.clone();
        let enter =
            compact::header_button(Button::new(SharedString::from(format!("map-open-{id}"))))
                .label(t!("timeline.call_go"))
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
        let title = format!("{}  /  {}", m.source.name, t!("timeline.call_map_key"));
        let sample = compact::header_button(Button::new(SharedString::from(format!(
            "map-argument-{call}"
        ))))
        .label(format!("{} s  K", axis::number(m.seconds.into())))
        .on_click(move |_, w, cx| {
            let (call, driver, axis) = (call.clone(), driver.clone(), pos.view.axis.id.clone());
            confirm(
                host.clone(),
                pos.clone(),
                title.clone(),
                t!("timeline.call_local").into_owned(),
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
        .label(t!("timeline.call_remove"))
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
            .text_color(cx.theme().primary)
            .child(format!(
                "ƒ {} · {}",
                m.source.name,
                t!("timeline.call_sample")
            ))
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
        let mut row = grid_row(34.).child(label).child(sample);
        if let Some(program) = model.function_program()
            && let Some(zipzi_core::function::FunctionDef::Curve(curve)) =
                program.definition(&m.driver)
        {
            row = row
                .children(function_curve::tools(
                    self.owner.clone(),
                    at,
                    &m.driver,
                    curve,
                    1.,
                    true,
                ))
                .h(compact::rem(64.))
                .child(self.scalar_plot(
                    at,
                    &m.driver,
                    curve,
                    (0., m.source.duration),
                    program.caller_count(&m.driver) == 1,
                    cx,
                ));
        }
        row.child(enter).child(remove).into_any_element()
    }
}
