//! Direct scalar applications share the parameter ruler and key selection
//! with ordinary shapes. A plot retains the existing curve gesture owner.
use super::{calls::Address, control_functions::grid_row, *};
use crate::ui::keyframe_mark::KeyframeMark;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::{function::FunctionDef, state::DocumentState};
use zipzi_editor_core::ParameterTimeline;

impl FunctionEditor {
    pub(super) fn parameter_property_rows(
        &self,
        channels: &mut Channels,
        model: &DocumentState,
        at: &Address,
        view: &ParameterTimeline,
        cx: &Context<Self>,
    ) {
        if channels.inspector {
            return;
        }
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        let Some(doc) = host.read(cx).editor.document() else {
            return;
        };
        let Some(program) = model.function_program() else {
            return;
        };
        for row in view.properties.iter() {
            let Some(FunctionDef::Curve(curve)) = program.definition(&row.source) else {
                continue;
            };
            let selected = view.property_selected(row);
            let writable = !view.linked_preview
                && row.local
                && doc
                    .ensure_editable(std::slice::from_ref(&row.property.target))
                    .is_ok();
            let current_key = std::iter::once(&curve.initial)
                .chain(curve.segments.iter().map(|s| &s.end))
                .find(|k| k.time == view.cursor);
            let stored = current_key.is_some();
            let last = stored && curve.segments.is_empty();
            let hint = if last {
                t!("timeline.last_property_key")
            } else if stored {
                t!("parameter.delete_keyform")
            } else {
                t!("parameter.add_keyform")
            };
            let id = row.id();
            let panel = self.id;
            let source = view.source();
            let document = at.document;
            let focus = self.focus.clone();
            let owner = self.owner.clone();
            let disconnect = row.property.address.clone();
            let label = row.property.name.clone();
            let widget = cx.weak_entity();
            let key = Button::new(SharedString::from(format!(
                "property-key-{}",
                row.application
            )))
            .ghost()
            .xsmall()
            .size(compact::rem(compact::NUMBER_CONTROL))
            .p_0()
            .icon(KeyframeMark::from(Some(stored)).icon())
            .accessibility_label(hint.clone().into_owned())
            .tooltip(hint)
            .disabled(!writable)
            .on_click(move |_, w, cx| {
                w.focus(&focus, cx);
                if last {
                    let Ok(Some(plan)) = owner.update(cx, |o, cx| {
                        if !o.prepare_property_inputs(document, w, cx)
                            || o.editor.active_id() != Some(document)
                        {
                            return None;
                        }
                        let doc = o.editor.document()?;
                        if doc.parameter_timeline()?.source() != source {
                            return None;
                        }
                        match doc.plan_function(zipzi_core::function::FunctionEdit::SetProperty {
                            address: disconnect.clone(),
                            source: None,
                        }) {
                            Ok(plan) => Some(plan),
                            Err(e) => {
                                o.complete_edit(Err(e), cx);
                                None
                            }
                        }
                    }) else {
                        return;
                    };
                    let _ = widget.update(cx, |this, cx| {
                        this.dismiss_add(w, cx);
                        this.parameter_review = Some(Rc::new(
                            super::parameter_axis::ParameterReview::Disconnect {
                                source,
                                row: id.clone(),
                                label: label.clone(),
                                plan,
                            },
                        ));
                        cx.notify();
                    });
                    return;
                }
                let _ = owner.update(cx, |o, cx| {
                    if !o.prepare_property_inputs(document, w, cx) {
                        return;
                    }
                    if let Some(b) = o.editor.timeline_binding(panel) {
                        o.editor.set_call_key_selection(b, None);
                    }
                    let result =
                        o.editor
                            .toggle_parameter_property_key(document, source, id.clone());
                    o.complete_edit(result, cx);
                });
            });
            let id = row.id();
            let focus = self.focus.clone();
            let owner = self.owner.clone();
            let name = &row.property.name;
            let local = if let zipzi_editor_core::TimelineChannelId::Property(
                StateProperty::MeshAppearance {
                    mesh: mesh_id,
                    channel,
                },
            ) = &row.property.channel
            {
                host.read(cx).editor.evaluated_frame().and_then(|frame| {
                    frame.local_appearance.get(mesh_id).and_then(|local| {
                        use super::calls::{Field, confirm};
                        let offset = local.offsets[*channel as usize]?;
                        let result = channel.get(local.character);
                        let ordinary = channel.get(local.ordinary);
                        let upper = if matches!(
                            channel,
                            zipzi_core::document::MeshAppearanceChannel::Opacity
                        ) {
                            f32::MAX
                        } else {
                            1.
                        };
                        let owner = self.owner.clone();
                        let address = at.clone();
                        let title = name.clone();
                        let definition = row.source.clone();
                        let key = current_key.map(|k| k.id.clone());
                        let coordinate = view.cursor;
                        Some(
                            Button::new(SharedString::from(format!(
                                "property-result-{}",
                                row.application
                            )))
                            .ghost()
                            .xsmall()
                            .label(format!("{offset:+.3} → {result:.3}"))
                            .tooltip(t!("timeline.local_result_scope"))
                            .disabled(!writable || key.is_none())
                            .on_click(move |_, w, cx| {
                                let Some(key) = key.clone() else {
                                    return;
                                };
                                let definition = definition.clone();
                                confirm(
                                    owner.clone(),
                                    address.clone(),
                                    title.clone(),
                                    t!("timeline.local_result_scope").into_owned(),
                                    Field::Number(result, 0., upper),
                                    move |text| {
                                        Ok(zipzi_core::function::FunctionEdit::MoveKey {
                                            definition: definition.clone(),
                                            key: key.clone(),
                                            coordinate,
                                            value: text.parse::<f32>()? - ordinary,
                                        })
                                    },
                                    w,
                                    cx,
                                );
                            }),
                        )
                    })
                })
            } else {
                None
            };
            let switch = matches!(row.property.channel,zipzi_editor_core::TimelineChannelId::Property(StateProperty::Constraint { channel,.. }) if channel.is_discrete());
            let toggle = switch.then(|| {
                let owner = self.owner.clone();
                let source = row.source.clone();
                let i = curve
                    .segments
                    .partition_point(|s| s.end.time <= view.cursor);
                let key = if i == 0 {
                    &curve.initial
                } else {
                    &curve.segments[i - 1].end
                };
                let current = key.value;
                let coordinate = key.time;
                let key = key.id.clone();
                Button::new(SharedString::from(format!("property-switch-{source}")))
                    .ghost()
                    .xsmall()
                    .label(if current == 0. { "0" } else { "1" })
                    .selected(current != 0.)
                    .disabled(!stored || !writable)
                    .on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |o, cx| {
                            if !o.prepare_property_inputs(document, w, cx) {
                                return;
                            }
                            let result = o.editor.edit_function_curve(
                                document,
                                &source,
                                &key,
                                zipzi_editor_core::FunctionCurveEdit::Move {
                                    coordinate,
                                    value: 1. - current,
                                },
                            );
                            o.complete_edit(result, cx);
                        });
                    })
            });
            let line = grid_row(ROW)
                .id(SharedString::from(format!(
                    "property-row-{}",
                    row.application
                )))
                .test_support()
                .aria_selected(selected)
                .w_full()
                .gap_1()
                .pr_1()
                .when(selected, |line| line.bg(cx.theme().primary.opacity(0.16)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(name.clone())
                        .on_mouse_down(MouseButton::Left, move |event, w, cx| {
                            w.focus(&focus, cx);
                            let _ = owner.update(cx, |o, cx| {
                                if let Some(b) = o.editor.timeline_binding(panel) {
                                    o.editor.set_call_key_selection(b, None);
                                }
                                let result = o.editor.select_parameter_row(
                                    document,
                                    source,
                                    id.clone(),
                                    event.modifiers.shift,
                                );
                                o.complete_edit(result, cx);
                            });
                        }),
                )
                .children(local)
                .when(!writable, |line| {
                    line.child(gpui_kit::component::Icon::new(IconName::Lock).xsmall())
                })
                .children(
                    (writable && !switch)
                        .then(|| {
                            function_curve::tools(
                                self.owner.clone(),
                                at,
                                &row.source,
                                curve,
                                1.,
                                true,
                                cx,
                            )
                        })
                        .flatten(),
                )
                .children(toggle)
                .child(key);
            channels.track(name, line, || {
                self.curve_track(
                    at,
                    &row.source,
                    curve,
                    if switch {
                        function_curve::ValueRange::Switch
                    } else {
                        row.property.range.into()
                    },
                    writable,
                    None,
                    &self.view,
                    cx,
                )
            });
        }
    }
}
