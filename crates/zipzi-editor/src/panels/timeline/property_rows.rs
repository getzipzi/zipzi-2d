//! Direct scalar applications share the parameter ruler and key selection
//! with ordinary shapes. A plot retains the existing curve gesture owner.
use super::{calls::Address, *};
use crate::ui::keyframe_mark::KeyframeMark;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::{function::FunctionDef, state::DocumentState};
use zipzi_editor_core::{ParameterGroup, ParameterPropertyRow, ParameterTimeline};

impl FunctionEditor {
    pub(super) fn parameter_group(
        &self,
        channels: &mut Channels,
        group: &ParameterGroup,
        model: &DocumentState,
        at: &Address,
        view: &ParameterTimeline,
        cx: &Context<Self>,
    ) -> bool {
        // Only matching descendants contribute markers. S/M always operates
        // on the cached, unfiltered group, even while folded.
        let labels = group
            .properties
            .iter()
            .map(|&i| view.properties[i].property.name.as_str())
            .chain(group.grids.iter().map(|&i| view.rows[i].label.as_str()));
        let Some(label) = labels.into_iter().find(|name| channels.matches(name)) else {
            return false;
        };
        let id = &group.id;
        let name = Self::row_name(id, &group.name);
        channels.track_with(label, ROW, |channels| {
            let preview = self.parameter_column(
                format!("{id:?}"),
                &name,
                view.source(),
                group.items.clone(),
                cx,
            );
            let selected = match id {
                TimelineRowId::Object(o) => self
                    .owner
                    .upgrade()
                    .is_some_and(|h| h.read(cx).editor.workspace_selection().contains(o)),
                _ => false,
            };
            let mut item = PropertyRow::timeline(
                id,
                self.timeline_icon(id, None, cx),
                name,
                0,
                selected,
                preview,
            );
            item.disclosure = Some(self.tree_toggle(id, cx));
            let id = id.clone();
            let line = item.render(
                self.view.mode,
                cx,
                cx.listener(move |this, _, window, cx| {
                    if this.allowed(window, cx) {
                        window.focus(&this.focus, cx);
                        this.toggle_group(id.clone(), cx);
                    }
                }),
            );
            let plot = self.parameter_summary(channels, group, model, view);
            (line.into_any_element(), plot.into_any_element())
        });
        if self.view.search.trim().is_empty() && self.view.collapsed.contains(id) {
            return false;
        }
        for &i in &group.properties {
            self.parameter_property_row(channels, model, at, view, &view.properties[i], cx);
        }
        true
    }

    fn parameter_summary(
        &self,
        channels: &Channels,
        group: &ParameterGroup,
        model: &DocumentState,
        view: &ParameterTimeline,
    ) -> Div {
        let range = self.view.time_range;
        let cursor = view.cursor;
        let mut times = Vec::new();
        for &i in &group.properties {
            let row = &view.properties[i];
            if channels.matches(&row.property.name)
                && let Some(FunctionDef::Curve(curve)) = model
                    .function_program()
                    .and_then(|p| p.definition(&row.source))
            {
                times.push(curve.initial.time);
                times.extend(curve.segments.iter().map(|s| s.end.time));
            }
        }
        for &i in &group.grids {
            let row = &view.rows[i];
            if channels.matches(&row.label) {
                times.extend_from_slice(&row.axes[row.horizontal].keys);
            }
        }
        times.sort_unstable_by(f32::total_cmp);
        times.dedup();
        div().relative().overflow_hidden().flex_1().h_full().child(
            canvas(
                |_, _, _| (),
                move |b, _, window, cx| {
                    drawing::paint_grid(b, range, 1., false, window, cx);
                    drawing::paint_head(b, range, cursor, None, cx.theme().primary, window);
                    let markers = drawing::KeyMarkers::new(cx);
                    for time in times {
                        let x = b.left() + b.size.width * drawing::time_x(time.into(), range, 1.);
                        markers.paint(window, point(x, b.center().y), false);
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }

    fn parameter_property_row(
        &self,
        channels: &mut Channels,
        model: &DocumentState,
        at: &Address,
        view: &ParameterTimeline,
        row: &ParameterPropertyRow,
        cx: &Context<Self>,
    ) {
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        let Some(doc) = host.read(cx).editor.document() else {
            return;
        };
        let Some(FunctionDef::Curve(curve)) = model
            .function_program()
            .and_then(|p| p.definition(&row.source))
        else {
            return;
        };
        let height = if self.view.mode == TimelineDisplayMode::Curves {
            channels.curve_height
        } else {
            ROW
        };
        channels.track_with(&row.property.name, height, |_| {
            let selected = view.property_selected(row);
            let writable = !view.linked_preview
                && row.local
                && doc
                    .ensure_editable(std::slice::from_ref(&row.property.target))
                    .is_ok();
            let current_key = function_curve::key_at(curve, view.cursor);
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
            let key = KeyframeMark::from(Some(stored))
                .labeled_button(
                    SharedString::from(format!("property-key-{}", row.application)),
                    !writable,
                    if selected && writable && !stored {
                        crate::keybindings::with_shortcut(
                            zipzi_editor_core::CommandId::TimelineKeySelection,
                            &hint,
                            cx,
                        )
                    } else {
                        hint.into_owned()
                    },
                    None,
                )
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
                            match doc.plan_function(
                                zipzi_core::function::FunctionEdit::SetProperty {
                                    address: disconnect.clone(),
                                    source: None,
                                },
                            ) {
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
                        Some((
                            offset,
                            Button::new(SharedString::from(format!(
                                "property-result-{}",
                                row.application
                            )))
                            .ghost()
                            .xsmall()
                            .label(format!("→ {result:.3}"))
                            .tooltip(format!(
                                "{offset:+.3} → {result:.3}\n{}",
                                t!("timeline.local_result_scope")
                            ))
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
                        ))
                    })
                })
            } else {
                None
            };
            let switch = matches!(
                row.property.channel,
                zipzi_editor_core::TimelineChannelId::Property(
                    StateProperty::Constraint { channel, .. }
                ) if channel.is_discrete()
            );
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
            let preview = self.parameter_column(
                format!("property-{}", row.application),
                name,
                source,
                Arc::from([id.clone()]),
                cx,
            );
            let field = if row.property.target.kind == zipzi_editor_core::ObjectKind::Parameter {
                name.as_str()
            } else {
                name.rsplit_once(" · ")
                    .map_or(name.as_str(), |(_, field)| field)
            };
            let mut item = PropertyRow::parameter(
                &id,
                track_icon::channel(&row.property.channel)
                    .text_color(self.track_color(&row.property.target, cx)),
                field.into(),
                selected,
                preview,
            );
            let (offset, result) = local.unzip();
            item.detail = offset.map(|value| format!("{value:+.3}"));
            item.value = result.map(IntoElement::into_any_element);
            if !writable {
                item.actions.push(
                    gpui_kit::component::Icon::new(IconName::Lock)
                        .xsmall()
                        .into_any_element(),
                );
            } else if !switch {
                item.actions.extend(function_curve::tools(
                    self.owner.clone(),
                    at,
                    &row.source,
                    curve,
                    1.,
                    true,
                    cx,
                ));
            }
            if let Some(toggle) = toggle {
                item.actions.push(toggle.into_any_element());
            }
            item.key = Some(key);
            let line = item.render(self.view.mode, cx, move |event, w, cx| {
                w.focus(&focus, cx);
                let _ = owner.update(cx, |o, cx| {
                    if let Some(b) = o.editor.timeline_binding(panel) {
                        o.editor.set_call_key_selection(b, None);
                    }
                    let result = o.editor.select_parameter_row(
                        document,
                        source,
                        id.clone(),
                        input::extend_selection(event),
                    );
                    o.complete_edit(result, cx);
                });
            });
            (
                line.into_any_element(),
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
                ),
            )
        });
    }
}
