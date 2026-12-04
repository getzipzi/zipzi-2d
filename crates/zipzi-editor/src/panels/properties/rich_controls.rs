//! Color fields and mesh-reference lists share the ordinary form lifecycle.
use super::*;
use crate::ui::color_picker::{ColorField, ColorPickerEvent, ColorPickerState};
use zipzi_editor_core::PropertyValue;

pub(super) struct ColorControl {
    pub state: Entity<ColorPickerState>,
    _event: Subscription,
}

impl PropertiesPanel {
    #[cfg(test)]
    pub(crate) fn color_value(&self, id: PropertyKey, cx: &App) -> Option<Rgba> {
        Some(self.colors.get(&id)?.state.read(cx).value())
    }

    pub(super) fn render_color(
        &mut self,
        id: PropertyKey,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = &self.form.fields[&id];
        let value = field.parsed.as_ref().unwrap_or(&field.baseline);
        let display = matches!(value, PropertyValue::DisplayColor(_));
        let rgba = match value {
            PropertyValue::Color([r, g, b]) => Rgba {
                r: *r,
                g: *g,
                b: *b,
                a: 1.,
            },
            PropertyValue::DisplayColor(Some(color)) => crate::theme::rgb8(*color),
            PropertyValue::DisplayColor(None) => self
                .target
                .as_ref()
                .zip(self.owner.upgrade())
                .and_then(|(target, owner)| {
                    let doc = owner.read(cx).editor.document()?;
                    crate::theme::ObjectColorKind::object(doc, &target.object)
                })
                .map_or_else(|| rgb(0), |kind| kind.swatch(cx)),
            _ => unreachable!("Color field must have a color value"),
        };
        if !self.colors.contains_key(&id) {
            let state = cx.new(|cx| ColorPickerState::new(rgba, false, window, cx));
            let epoch = self.epoch;
            let event = cx.subscribe_in(&state, window, move |this, source, event, window, cx| {
                if !this.allowed(epoch, window, cx)
                    || this
                        .colors
                        .get(&id)
                        .is_none_or(|control| &control.state != source)
                {
                    return;
                }
                match event {
                    ColorPickerEvent::Begin => this.begin_preview(id, cx),
                    ColorPickerEvent::Preview(color) => this.update_preview_value(
                        id,
                        if display {
                            PropertyValue::DisplayColor(Some(crate::theme::to_rgb8(*color)))
                        } else {
                            PropertyValue::Color([color.r, color.g, color.b])
                        },
                        window,
                        cx,
                    ),
                    ColorPickerEvent::Commit(_)
                        if this.preview.as_ref().is_some_and(|(field, _)| *field == id) =>
                    {
                        this.finish_preview(cx)
                    }
                    ColorPickerEvent::Cancel
                        if this.preview.as_ref().is_some_and(|(field, _)| *field == id) =>
                    {
                        this.cancel_preview(cx)
                    }
                    ColorPickerEvent::Reset if display => {
                        if this.preview.as_ref().is_none_or(|(field, _)| *field != id) {
                            this.begin_preview(id, cx);
                        }
                        this.update_preview_value(
                            id,
                            PropertyValue::DisplayColor(None),
                            window,
                            cx,
                        );
                        this.finish_preview(cx);
                    }
                    _ => {}
                }
            });
            self.colors.insert(
                id,
                ColorControl {
                    state,
                    _event: event,
                },
            );
        }
        let label = t!(self.field_spec(id).label).into_owned();
        let state = self.colors[&id].state.clone();
        state.update(cx, |state, cx| {
            state.sync(rgba, label, disabled, window, cx)
        });
        ColorField::new(format!("property-color-{}", id.name()), &state)
            .input_id(format!("property-input-{}", id.name()))
            .when(display, |field| field.reset_override())
            .when_some(self.field_spec(id).reset_color, |field, color| {
                field.reset_color(rgb(color))
            })
            .into_any_element()
    }

    pub(super) fn render_references(
        &mut self,
        id: PropertyKey,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let select = self.render_select(id, disabled, window, cx);
        let effect = zipzi_editor_core::property::document::is_motion_effect_field(id);
        let kind = if effect {
            zipzi_editor_core::ObjectKind::Parameter
        } else {
            zipzi_editor_core::ObjectKind::Mesh
        };
        let remove_label = if effect {
            "properties.remove_effect_parameter"
        } else {
            "properties.remove_mask"
        };
        let ids = match &self.form.fields[&id].parsed {
            Ok(PropertyValue::References(ids)) => Arc::new(ids.clone()),
            _ => Arc::new(vec![]),
        };
        let index = self.owner.upgrade().and_then(|owner| {
            owner
                .read(cx)
                .editor
                .document()
                .map(|doc| doc.object_index())
        });
        let mut body = div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(compact::rem(compact::GAP));
        let owner = self.owner.clone();
        let context = owner
            .upgrade()
            .and_then(|v| crate::authoring::AuthoringContext::capture(&v.read(cx).editor));
        let epoch = self.epoch;
        if !ids.is_empty() {
            let panel = cx.entity();
            let count = ids.len();
            let scroll = self.selects[&id].reference_scroll.clone();
            let list = uniform_list(
                SharedString::from(format!("property-references-{}", id.name())),
                count,
                move |range, _, cx| {
                    panel.update(cx, |_, cx| {
                        range
                            .map(|slot| {
                                let reference = ids[slot].clone();
                                let object = ObjectRef::new(kind, &reference);
                                let label = if let Some(runtime_id) =
                                    effect.then(|| reference.strip_prefix("runtime:")).flatten()
                                {
                                    format!("{} · {runtime_id}", t!("authoring.unresolved"))
                                } else if effect && reference.starts_with("unconfigured:") {
                                    t!("authoring.unconfigured").into_owned()
                                } else {
                                    index
                                        .as_ref()
                                        .map_or(reference.as_str(), |index| index.name(&object))
                                        .to_owned()
                                };
                                div()
                                    .h(compact::rem(compact::ROW))
                                    .flex()
                                    .items_center()
                                    .w_full()
                                    .min_w_0()
                                    .gap(compact::rem(compact::GAP))
                                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                                    .when_some(
                                        context.filter(|_| {
                                            index.as_ref().is_some_and(|i| i.get(&object).is_some())
                                        }),
                                        |row, c| {
                                            row.child(crate::ui::object_reference::locate_button(
                                                &format!("property-{}-{slot}", id.name()),
                                                owner.clone(),
                                                c,
                                                object,
                                            ))
                                        },
                                    )
                                    .child(
                                        compact::field_action(Button::new(SharedString::from(
                                            format!("property-remove-{}-{slot}", id.name()),
                                        )))
                                        .icon(gpui_kit::assets::IconName::X)
                                        .disabled(disabled)
                                        .accessibility_label(t!(remove_label, name = label.clone()))
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                if this.allowed(epoch, window, cx) {
                                                    if let Ok(PropertyValue::References(ids)) =
                                                        &this.form.fields[&id].parsed
                                                    {
                                                        let remaining = ids
                                                            .iter()
                                                            .filter(|value| **value != reference)
                                                            .cloned()
                                                            .collect();
                                                        this.set_value(
                                                            id,
                                                            PropertyValue::References(remaining),
                                                            cx,
                                                        );
                                                    }
                                                }
                                            }),
                                        ),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    })
                },
            )
            .track_scroll(&scroll)
            .h(compact::rem(compact::ROW * count.min(4) as f32))
            .w_full();
            body = body.child(
                div()
                    .id(SharedString::from(format!(
                        "property-references-{}",
                        id.name()
                    )))
                    .test_support()
                    .relative()
                    // Both this list and the enclosing Properties viewport use
                    // overlay scrollbars. Keep delete buttons outside their hit area.
                    .pr(gpui_kit::base::Scrollbar::width())
                    // The inner list handles wheel input before this wrapper. Keep the
                    // inspector from scrolling the reference field out of view with it.
                    .when(count > 4, |field| {
                        field.on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    })
                    .child(list)
                    .vertical_scrollbar(&scroll),
            );
        }
        body.child(select).into_any_element()
    }
}
