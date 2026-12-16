//! Motion outputs displayed against a character control. Double-click and
//! source writes resolve the same instance path as the playhead.
use super::{
    calls::{Address, Field, confirm, confirm_batch, confirm_operation},
    control_functions::grid_row,
    *,
};
use zipzi_core::{
    function::{CHARACTER_INSTANCE, Domain, FunctionEdit},
    state::DocumentState,
};
use zipzi_editor_core::{MappedMotion, PanelKind, ParameterTimeline, WorkspaceKind};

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
        view: &ParameterTimeline,
        at: &Address,
        m: MappedMotion,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Domain::Control(d) = view.context.axis.domain else {
            unreachable!()
        };
        let fraction = |v: f32| (v - d.minimum) / (d.maximum - d.minimum).max(f32::MIN_POSITIVE);
        let host = self.owner.clone();
        let id = m.call.clone();
        let document = at.document;
        let at_open = at.clone();
        let enter =
            compact::header_button(Button::new(SharedString::from(format!("map-open-{id}"))))
                .label(t!("timeline.call_go"))
                .on_click(move |_, w, cx| {
                    let _ = host.update(cx, |o, cx| {
                        if !at_open.valid(o) {
                            return;
                        }
                        if !o.editor.function_editor_enabled() {
                            o.switch_workspace(WorkspaceKind::Animation, w, cx);
                            if o.editor.workspace() != WorkspaceKind::Animation {
                                return;
                            }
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
        if let Some(h) = self.owner.upgrade()
            && h.read(cx).editor.function_editor_enabled()
        {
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
            if let Some(doc) = h.read(cx).editor.document()
                && let Some(program) = doc.skeletal_document().function_program()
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
            return row.child(enter).child(remove).into_any_element();
        }
        let mut list = div().flex().flex_col().flex_shrink_0().child(
            grid_row(26.)
                .child(
                    div()
                        .text_color(cx.theme().primary)
                        .child(m.source.name.clone()),
                )
                .child(sample)
                .child(enter)
                .child(remove),
        );
        let uses = self
            .owner
            .upgrade()
            .and_then(|o| {
                let model = o.read(cx).editor.document()?.skeletal_document();
                Some(
                    model
                        .function_program()?
                        .locations(&m.source.function)
                        .into_iter()
                        .map(|l| {
                            let name = model
                                .motion_source(&l.instance)
                                .map(|s| s.name.clone())
                                .unwrap_or_else(|| t!("timeline.character").into_owned());
                            if l.path.is_empty() {
                                name
                            } else {
                                format!("{name} › {}", l.path.join(" › "))
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            })
            .unwrap_or_default();
        for track in m.tracks {
            let (pos, host, id, call) =
                (at.clone(), self.owner.clone(), track.track, m.call.clone());
            let title = format!(
                "{} · {}  ›  {}",
                t!("timeline.call_source"),
                m.source.name,
                track.name
            );
            let desc = format!(
                "{} s  ·  {}  {}",
                axis::number(m.seconds.into()),
                t!("timeline.call_uses"),
                uses
            );
            let button = compact::header_button(Button::new(SharedString::from(format!(
                "map-key-{call}-{id}"
            ))))
            .label(format!("{}  K", axis::number(track.value.into())))
            .disabled(track.projection.is_none())
            .on_click(move |_, w, cx| {
                let (id, call) = (id.clone(), call.clone());
                confirm_operation(
                    host.clone(),
                    pos.clone(),
                    title.clone(),
                    desc.clone(),
                    Field::Number(track.value, -1e6, 1e6),
                    move |doc, s| doc.plan_mapped_key(&call, &id, s.parse()?),
                    w,
                    cx,
                );
            });
            let label = div()
                .w(self.item_column_width())
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(format!("{} · {:?}", track.name, track.channel)),
                )
                .child(button);
            let mut plot = div().flex_1().h_full().relative().overflow_hidden();
            if let Some(projection) = track.projection {
                for (i, k) in projection.keys.iter().enumerate() {
                    let x = fraction(k.time);
                    if !(0.0..=1.).contains(&x) {
                        continue;
                    }
                    let mode = projection.segments.get(i).and_then(|s| s.hold);
                    let marker = match mode {
                        Some(zipzi_editor_core::Hold::Left) => "◆─",
                        Some(zipzi_editor_core::Hold::Right) => "◆┐",
                        None => "◆",
                    };
                    plot = plot.child(
                        div()
                            .absolute()
                            .left(relative(x))
                            .ml(compact::rem(-4.))
                            .text_color(cx.theme().primary)
                            .child(marker),
                    );
                }
                for handles in projection.segments.iter().filter_map(|s| s.handles) {
                    for p in handles {
                        plot = plot.child(
                            div()
                                .absolute()
                                .left(relative(fraction(p.time)))
                                .ml(compact::rem(-2.))
                                .text_color(cx.theme().muted_foreground)
                                .child("○"),
                        );
                    }
                }
            } else {
                plot = plot.child(t!("timeline.call_readonly"));
            }
            list = list.child(
                grid_row(ROW).child(label).child(
                    plot.child(
                        div()
                            .absolute()
                            .left(relative(fraction(view.cursor)))
                            .w(px(1.))
                            .h_full()
                            .bg(cx.theme().primary),
                    ),
                ),
            );
        }
        list.into_any_element()
    }
}
