//! Motion outputs displayed against a character control. Double-click and
//! source writes resolve the same instance path as the playhead.
use super::{
    calls::{Address, Field, confirm},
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
        panel: WeakEntity<Self>,
    ) -> Option<AnyElement> {
        let choices = view.mapping_choices(model);
        if choices.is_empty() {
            return None;
        }
        let at = at.clone();
        let view = view.clone();
        let host = self.owner.clone();
        let Domain::Control(_) = view.context.axis.domain else {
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
                            let caption = if reverse {
                                format!("{} · {}", source.name, t!("timeline.call_reverse"))
                            } else {
                                source.name.clone()
                            };
                            let label = caption.clone();
                            let source = source.clone();
                            let timeline = view.clone();
                            let panel = panel.clone();
                            let (at, host) = (at.clone(), host.clone());
                            m = m.item(
                                PopupMenuItem::element(move |_, _| {
                                    div().id(id.clone()).test_support().child(label.clone())
                                })
                                .on_click(move |_, w, cx| {
                                    if source.discrete.is_empty() {
                                        at.apply(
                                            &host,
                                            timeline.mapping_edits(&source, reverse),
                                            w,
                                            cx,
                                        );
                                    } else {
                                        let _ = panel.update(cx, |this, cx| {
                                            this.add_panel = None;
                                            cx.notify();
                                        });
                                        MappingDialog::open(
                                            host.clone(),
                                            at.clone(),
                                            timeline.clone(),
                                            source.clone(),
                                            reverse,
                                            None,
                                            w,
                                            cx,
                                        );
                                    }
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
                        o.show_panel(PanelKind::FunctionEditor, w, cx);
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
            at.axis().name,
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
            let (call, driver, axis) = (call.clone(), driver.clone(), pos.axis().id.clone());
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
                Field::Immediate,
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
        if channels.inspector {
            for output in &m.source.discrete {
                let Some(app) = output
                    .existing
                    .clone()
                    .filter(|_| output.caller.as_ref() == Some(&m.call))
                else {
                    continue;
                };
                let host = self.owner.clone();
                let address = at.clone();
                let key = app.clone();
                let remove =
                    compact::button(Button::new(SharedString::from(format!("unmap-{app}"))))
                        .label(t!("sequence.disconnect"))
                        .on_click(move |_, w, cx| {
                            address.apply(
                                &host,
                                vec![FunctionEdit::RemoveDiscrete { id: app.clone() }],
                                w,
                                cx,
                            )
                        });
                let target = m
                    .source
                    .presets
                    .iter()
                    .position(|id| id == &output.preset)
                    .unwrap();
                let name = &m.source.targets[target];
                channels.properties(&key, name, name.clone(), remove);
            }
            channels.properties(
                &m.call,
                &m.source.name,
                m.source.name.clone(),
                grid_row(ROW).gap_1().child(enter).child(remove),
            );
            return;
        }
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
            let controls = row;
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
        } else {
            channels.properties(&m.call, &m.source.name, row, actions);
        }
    }
}

use zipzi_editor_core::{EditPreview, FunctionTarget, MotionMapping};

/// Rebuild only on an explicit choice. The confirmed draft is the one sampled here.
struct MappingDialog {
    host: WeakEntity<EditorView>,
    at: Address,
    view: ParameterTimeline,
    source: MotionMapping,
    reverse: bool,
    enabled: Vec<bool>,
    replace: bool,
    preview: Option<EditPreview<FunctionTarget>>,
    summary: String,
}

impl MappingDialog {
    fn open(
        host: WeakEntity<EditorView>,
        at: Address,
        view: ParameterTimeline,
        source: MotionMapping,
        reverse: bool,
        target: Option<&str>,
        w: &mut Window,
        cx: &mut App,
    ) {
        let first = source
            .discrete
            .iter()
            .find(|d| d.available && target.is_none_or(|id| d.target == id));
        let enabled = source
            .presets
            .iter()
            .map(|id| first.is_some_and(|d| d.preset == *id))
            .collect();
        let panel = cx.new(|cx| {
            let mut dialog = Self {
                host,
                at,
                view,
                source,
                reverse,
                enabled,
                replace: false,
                preview: None,
                summary: String::new(),
            };
            dialog.refresh(cx);
            dialog
        });
        w.open_dialog(cx, move |d, _, cx| {
            d.title(t!("sequence.outputs"))
                .w(compact::scaled(520., cx))
                .child(panel.clone())
        });
    }
    fn replacing(&self) -> Vec<String> {
        self.source
            .presets
            .iter()
            .zip(&self.enabled)
            .filter_map(|(id, &on)| {
                if !on {
                    return None;
                }
                self.source
                    .discrete
                    .iter()
                    .find(|d| d.preset == *id)?
                    .existing
                    .clone()
            })
            .collect()
    }
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.preview = None;
        self.summary.clear();
        if !self.enabled.contains(&true) {
            cx.notify();
            return;
        }
        let replacing = self.replacing();
        if !replacing.is_empty() && !self.replace {
            cx.notify();
            return;
        }
        let Some(host) = self.host.upgrade() else {
            return;
        };
        let o = host.read(cx);
        if !self.at.valid(o) {
            return;
        }
        let mut source = self.source.clone();
        source.presets = self
            .source
            .presets
            .iter()
            .zip(&self.enabled)
            .filter(|(_, on)| **on)
            .map(|(id, _)| id.clone())
            .collect();
        let mut edits = replacing
            .into_iter()
            .map(|id| FunctionEdit::RemoveDiscrete { id })
            .collect::<Vec<_>>();
        edits.extend(self.view.mapping_edits(&source, self.reverse));
        match o.editor.document().unwrap().plan_functions(edits) {
            Err(e) => self.summary = e.to_string(),
            Ok(plan) => {
                let model = plan.snapshot().snapshot.document();
                let axis = &self.view.context.axis.id;
                let cursor = self.view.cursor;
                match zipzi_core::evaluation::sample_character_inputs(
                    model,
                    |id| {
                        if id == axis {
                            Some(cursor)
                        } else {
                            self.view.context.fixed.get(id).copied()
                        }
                    },
                    None,
                ) {
                    Ok(values) => {
                        let values = values.unwrap_or_default();
                        self.summary = source
                            .discrete
                            .iter()
                            .filter(|d| source.presets.contains(&d.preset))
                            .map(|d| {
                                if d.sequence {
                                    values
                                        .sequences
                                        .get(&d.target)
                                        .map_or_else(|| "—".into(), |f| format!("#{f}"))
                                } else {
                                    match values.slots.get(&d.target) {
                                        None => "—".into(),
                                        Some(None) => "∅".into(),
                                        Some(Some(id)) => model
                                            .slot(&d.target)
                                            .and_then(|s| {
                                                s.placeholders.iter().find(|p| p.id == *id)
                                            })
                                            .map_or_else(|| id.clone(), |p| p.name.clone()),
                                    }
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(" · ");
                        self.preview = Some(plan);
                    }
                    Err(e) => self.summary = e.message,
                }
            }
        }
        cx.notify();
    }
    fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.preview.take() else {
            return;
        };
        let result = self
            .host
            .update(cx, |o, cx| -> anyhow::Result<()> {
                anyhow::ensure!(
                    self.at.valid(o)
                        && o.prepare_property_inputs(self.at.document, w, cx)
                        && self.at.valid(o),
                    "Stale motion mapping"
                );
                o.editor.execute_function(self.at.document, &plan)?;
                o.complete_edit(Ok(()), cx);
                Ok(())
            })
            .and_then(|r| r);
        match result {
            Ok(()) => w.close_dialog(cx),
            Err(e) => {
                self.summary = e.to_string();
                cx.notify();
            }
        }
    }
}

impl Render for MappingDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Domain::Control(d) = self.view.context.axis.domain else {
            unreachable!()
        };
        let (a, b) = if self.reverse {
            (self.source.duration, 0.)
        } else {
            (0., self.source.duration)
        };
        let mut rows = div()
            .id("motion-output-list")
            .max_h(px(240.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        for (i, (id, label)) in self
            .source
            .presets
            .iter()
            .zip(&self.source.targets)
            .enumerate()
        {
            let preset = self.source.discrete.iter().find(|d| d.preset == *id);
            let mut label = label.clone();
            if let Some(d) = preset {
                let kind = if d.sequence {
                    t!("sequence.title")
                } else {
                    t!("skeletal.slot")
                };
                label = format!("{label} · {kind}");
                if let Some(old) = &d.caller {
                    label.push_str(&format!(" ← {old}"));
                }
                if !d.available {
                    label.push_str(&format!(" · {}", t!("sequence.disabled")));
                }
            }
            let selected = self.enabled[i];
            rows = rows.child(
                compact::button(Button::new(("map-output", i)))
                    .label(format!("{}  {label}", if selected { "✓" } else { "○" }))
                    .selected(selected)
                    .disabled(preset.is_some_and(|d| !d.available))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.enabled[i] = !s.enabled[i];
                        s.replace = false;
                        s.refresh(cx);
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(format!(
                "{}   {} … {}  →  {}   {a} … {b} s",
                self.view.context.axis.name, d.minimum, d.maximum, self.source.name
            ))
            .child(rows)
            .when(!self.replacing().is_empty(), |v| {
                v.child(
                    compact::button(Button::new("map-replace"))
                        .selected(self.replace)
                        .label(t!("sequence.replace"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.replace = !s.replace;
                            s.refresh(cx);
                        })),
                )
            })
            .child(format!("{} → {}", self.view.cursor, self.summary))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        compact::button(Button::new("map-cancel"))
                            .label(t!("sequence.cancel"))
                            .on_click(|_, w, cx| w.close_dialog(cx)),
                    )
                    .child(
                        compact::button(Button::new("map-confirm"))
                            .primary()
                            .label(t!("sequence.apply"))
                            .disabled(self.preview.is_none())
                            .on_click(cx.listener(|s, _, w, cx| s.submit(w, cx))),
                    ),
            )
    }
}

pub(crate) fn property_menu(host: WeakEntity<EditorView>, object: &str) -> AnyElement {
    let object = object.to_owned();
    compact::button(Button::new("map-discrete"))
        .label(t!("timeline.call_map"))
        .dropdown_caret(true)
        .w_full()
        .dropdown_menu(move |menu, _, cx| {
            let mut menu = compact::menu(menu);
            let Some(owner) = host.upgrade() else {
                return menu;
            };
            let Some(doc) = owner.read(cx).editor.document() else {
                return menu;
            };
            let model = doc.skeletal_document();
            let target = model
                .sequence_source(&object)
                .map_or(object.as_str(), |p| p.0);
            let revision = model.content_id();
            let choices = MotionMapping::for_property(&model, target);
            for id in model.parameter_order() {
                let name = &model.parameter(id).unwrap().name;
                for item in &choices {
                    let (host, axis, source, target) =
                        (host.clone(), id.clone(), item.clone(), target.to_owned());
                    menu = menu.item(
                        PopupMenuItem::new(format!("{name} → {}", source.name)).on_click(
                            move |_, w, cx| {
                                let result = host.update(cx, |o, cx| {
                                    let document = o.editor.active_id()?;
                                    if !o.prepare_property_inputs(document, w, cx)
                                        || o.editor.document()?.skeletal_document().content_id()
                                            != revision
                                    {
                                        return None;
                                    }
                                    if let Err(error) =
                                        o.editor.open_character_axis(document, &axis)
                                    {
                                        o.complete_edit(Err(error), cx);
                                        return None;
                                    }
                                    o.show_panel(PanelKind::FunctionEditor, w, cx);
                                    o.redraw(cx);
                                    let view = o.editor.document()?.parameter_timeline()?;
                                    let at = Address {
                                        document,
                                        target: o.editor.inspection_context_token()?,
                                        revision,
                                        parameter_source: Some(view.source()),
                                        view: view.context.clone().into(),
                                        at: view.cursor,
                                    };
                                    Some((at, view))
                                });
                                if let Ok(Some((at, view))) = result {
                                    MappingDialog::open(
                                        host.clone(),
                                        at,
                                        view,
                                        source.clone(),
                                        false,
                                        Some(&target),
                                        w,
                                        cx,
                                    );
                                }
                            },
                        ),
                    );
                }
            }
            if choices.is_empty() || model.parameter_order().is_empty() {
                menu = menu.item(PopupMenuItem::new(t!("sequence.disabled")).disabled(true));
            }
            menu
        })
        .into_any_element()
}
