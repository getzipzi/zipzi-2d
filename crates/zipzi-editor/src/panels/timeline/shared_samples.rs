//! Owner-specific parameter operations. Show all affected users before a
//! shared table is resized. Offscreen mappings always refer to a stored Part cell.
use super::{
    calls::{Address, Field, confirm_action},
    parameter_axis::ParameterReview,
    *,
};
use zipzi_editor_core::{ObjectRef, ParameterTimeline, SampleAction as A, SampleState as S};

impl FunctionEditor {
    pub(super) fn sample_address(
        &self,
        document: DocumentId,
        view: &ParameterTimeline,
        cx: &App,
    ) -> Option<Address> {
        let host = self.owner.upgrade()?;
        let editor = &host.read(cx).editor;
        Some(Address {
            document,
            parameter_source: Some(view.source()),
            target: editor.inspection_context_token()?,
            revision: editor.document()?.skeletal_document().content_id(),
            view: view.context.clone().into(),
            at: view.cursor,
        })
    }
    fn sample_number(
        &self,
        at: &Address,
        object: &ObjectRef,
        title: &str,
        label: String,
        field: Field,
        action: impl Fn(&str) -> anyhow::Result<A> + Clone + 'static,
    ) -> AnyElement {
        let (owner, at, object, title) = (
            self.owner.clone(),
            at.clone(),
            object.clone(),
            title.to_string(),
        );
        Button::new(SharedString::from(format!(
            "sample-value-{}-{label}",
            object.id
        )))
        .ghost()
        .xsmall()
        .label(label)
        .on_click(move |_, w, cx| {
            let object = object.clone();
            let source = at.parameter_source.unwrap();
            let action = action.clone();
            confirm_action(
                owner.clone(),
                at.clone(),
                title.clone(),
                axis::number(at.at.into()),
                field.clone(),
                move |editor, doc, text| {
                    let plan = editor.document().unwrap().plan_parameter_sample(
                        source,
                        &object,
                        action(text)?,
                    )?;
                    editor.execute_parameter_sample(doc, &plan)
                },
                w,
                cx,
            );
        })
        .into_any_element()
    }

    pub(super) fn glue_strength(
        &self,
        document: DocumentId,
        view: &ParameterTimeline,
        n: usize,
        locked: bool,
        cx: &App,
    ) -> Option<AnyElement> {
        let row = &view.rows[n];
        if locked || view.linked_preview || row.target.kind != zipzi_editor_core::ObjectKind::Glue {
            return None;
        }
        let host = self.owner.upgrade()?;
        let model = host.read(cx).editor.document()?.skeletal_document();
        let S::Glue { strength, .. } = view.sample_state(&model, &row.target)? else {
            return None;
        };
        Some(self.sample_number(
            &self.sample_address(document, view, cx)?,
            &row.target,
            &row.label,
            format!("{strength:.3}"),
            Field::Number(strength, 0., 1.),
            |s| Ok(A::Strength(s.parse()?)),
        ))
    }

    pub(super) fn shared_rows(
        &self,
        channels: &mut Channels,
        document: DocumentId,
        view: &Arc<ParameterTimeline>,
        cx: &Context<Self>,
    ) {
        if view.shared.is_empty() || channels.inspector {
            return;
        }
        let Some(at) = self.sample_address(document, view, cx) else {
            return;
        };
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        let Some(doc) = host.read(cx).editor.document() else {
            return;
        };
        let model = doc.skeletal_document();
        let locks = doc.object_state_index();
        let source = view.source();
        for (i, row) in view.shared.iter().enumerate() {
            // A shared row selects its actual owner. It never enters the
            // ordinary multi-row keying set, even for a single user.
            let owner = &row.owner;
            let selected = doc.context().selections.contains(owner);
            let target = owner.clone();
            let editor = self.owner.clone();
            let focus = self.focus.clone();
            let mut controls = div()
                .w_full()
                .flex()
                .items_center()
                .gap_1()
                .px_1()
                .when(selected, |line| line.bg(cx.theme().primary.opacity(0.16)))
                .child(track_icon::badge(
                    gpui_kit::component::Icon::new(IconName::Grid2x2)
                        .text_color(self.track_color(owner, cx)),
                ))
                .child(
                    div()
                        .id(SharedString::from(format!("shared-row-{}", owner.id)))
                        .test_support()
                        .aria_selected(selected)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(row.label.clone())
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            window.focus(&focus, cx);
                            let _ = editor.update(cx, |o, cx| {
                                if !o.prepare_property_inputs(document, window, cx) {
                                    return;
                                }
                                let result = o
                                    .editor
                                    .select_workspace_objects(document, vec![target.clone()]);
                                o.complete_edit(result, cx);
                            });
                        }),
                );
            let disabled = view.linked_preview
                || locks.is_locked(owner)
                || row.users.iter().any(|u| locks.is_locked(u))
                || row
                    .parent
                    .is_some_and(|n| locks.is_locked(&view.rows[n].binding_ref()));
            let change = |action: A, label: String, title: String| {
                let address = at.clone();
                let (host, panel, object) = (self.owner.clone(), cx.weak_entity(), owner.clone());
                let summary = format!(
                    "{} · {} · {}",
                    title,
                    row.label,
                    axis::number(view.cursor.into())
                );
                Button::new(SharedString::from(format!(
                    "shared-{}-{action:?}",
                    object.id
                )))
                .ghost()
                .xsmall()
                .label(label)
                .accessibility_label(title.clone())
                .tooltip(SharedString::from(title))
                .disabled(disabled)
                .on_click(move |_, w, cx| {
                    let Ok(Some(plan)) = host.update(cx, |o, cx| {
                        if o.editor.active_id() != Some(document)
                            || !o.prepare_property_inputs(document, w, cx)
                        {
                            return None;
                        }
                        match o
                            .editor
                            .document()?
                            .plan_parameter_sample(source, &object, action)
                        {
                            Ok(plan) => Some(plan),
                            Err(e) => {
                                o.complete_edit(Err(e), cx);
                                None
                            }
                        }
                    }) else {
                        return;
                    };
                    let _ = panel.update(cx, |this, cx| {
                        let review = Rc::new(ParameterReview::Shared {
                            summary: summary.clone(),
                            plan,
                        });
                        if matches!(action, A::Insert | A::MakeLocal) {
                            this.open_add(&address, Some(review), w, cx);
                            return;
                        }
                        w.focus(&this.focus, cx);
                        this.parameter_review = Some(review);
                        cx.notify();
                    });
                })
            };
            let state = view.sample_state(&model, owner);
            match state {
                Some(S::Table { stored, base }) => {
                    if stored {
                        if base {
                            controls = controls.child(t!("timeline.sample_base").into_owned())
                        } else {
                            controls = controls
                                .child(change(
                                    A::SetBase,
                                    t!("timeline.sample_base").into_owned(),
                                    t!("timeline.make_base").into_owned(),
                                ))
                                .child(change(
                                    A::Delete,
                                    "−".into(),
                                    t!("parameter.delete_keyform").into_owned(),
                                ))
                        }
                    } else {
                        controls = controls.child(change(
                            A::Insert,
                            "+".into(),
                            t!("parameter.add_keyform").into_owned(),
                        ))
                    }
                }
                Some(S::Constraint { stored, weight }) => {
                    if !disabled && stored {
                        controls = controls.child(self.sample_number(
                            &at,
                            owner,
                            &row.label,
                            format!("{weight:.3}"),
                            Field::Number(weight, 0., 1.),
                            |s| Ok(A::Weight(s.parse()?)),
                        ));
                    } else {
                        controls = controls.child(format!("{weight:.3}"))
                    }
                    if !stored {
                        controls = controls.child(change(
                            A::Insert,
                            "+".into(),
                            t!("parameter.add_keyform").into_owned(),
                        ))
                    } else if row.keys.len() > 1 {
                        controls = controls.child(change(
                            A::Delete,
                            "−".into(),
                            t!("parameter.delete_keyform").into_owned(),
                        ))
                    }
                }
                Some(S::Offscreen {
                    slot,
                    slots,
                    references,
                    opacity,
                    ..
                }) => {
                    let name =
                        slot.map_or_else(|| "∅".to_string(), |s| format!("#{s} ×{references}"));
                    if !disabled && slots > 0 {
                        let title = format!(
                            "{} · {} 0…{}",
                            row.label,
                            t!("timeline.appearance_slot"),
                            slots - 1
                        );
                        controls = controls.child(self.sample_number(
                            &at,
                            owner,
                            &title,
                            name.clone(),
                            Field::Name(slot.unwrap_or(0).to_string()),
                            |s| Ok(A::Map(Some(s.parse()?))),
                        ));
                    } else {
                        controls = controls.child(name.clone())
                    }
                    if slot.is_some() {
                        if !disabled {
                            let title =
                                format!("{} · {name} · {}", row.label, t!("properties.opacity"));
                            controls = controls.child(self.sample_number(
                                &at,
                                owner,
                                &title,
                                format!("{opacity:.3}"),
                                Field::Number(opacity, 0., f32::MAX),
                                |s| Ok(A::Opacity(s.parse()?)),
                            ));
                        } else {
                            controls = controls.child(format!("{opacity:.3}"))
                        }
                        controls = controls.child(change(
                            A::Map(None),
                            "∅".into(),
                            t!("timeline.neutral_slot").into_owned(),
                        ));
                    }
                    if references != 1 {
                        controls = controls.child(change(
                            A::MakeLocal,
                            "+".into(),
                            t!("timeline.local_slot").into_owned(),
                        ));
                    }
                }
                _ => controls = controls.child("—"),
            }
            let range = self.view.time_range;
            let axis = view.clone();
            let owner = self.owner.clone();
            let panel = cx.weak_entity();
            let title = row.label.clone();
            channels.track(&row.label, controls, || {
                let samples = axis.clone();
                let mapped = axis.mapped_samples(&model, row);
                div()
                    .id(("shared-samples", i))
                    .test_support()
                    .size_full()
                    .relative()
                    .overflow_hidden()
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, w, cx| {
                                drawing::paint_grid(b, range, 1., false, w, cx);
                                drawing::paint_head(
                                    b,
                                    range,
                                    axis.cursor,
                                    None,
                                    cx.theme().primary,
                                    w,
                                );
                                let row = &axis.shared[i];
                                let markers = drawing::KeyMarkers::new(cx);
                                for (index, &v) in row.keys.iter().enumerate() {
                                    let p = point(
                                        b.left()
                                            + b.size.width * drawing::time_x(v.into(), range, 1.),
                                        b.center().y,
                                    );
                                    markers.sample(
                                        w,
                                        p,
                                        selected && v == axis.cursor,
                                        mapped.as_ref().is_some_and(|slots| !slots[index]),
                                    );
                                }
                            },
                        )
                        .absolute()
                        .inset_0()
                        .size_full(),
                    )
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(title.clone()).build(w, cx)
                    })
                    .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                        let Some(panel) = panel.upgrade() else { return };
                        let b = panel.read(cx).ruler.get();
                        let distance = |v: f32| {
                            (b.left() + b.size.width * drawing::time_x(v.into(), range, 1.)
                                - ev.position.x)
                                .abs()
                        };
                        let value = samples.shared[i]
                            .keys
                            .iter()
                            .copied()
                            .min_by_key(|&v| distance(v))
                            .filter(|&v| distance(v) <= compact::scaled(6., cx));
                        if let Some(x) = value.filter(|_| !samples.linked_preview) {
                            let _ = owner.update(cx, |o, cx| {
                                if !o.prepare_property_inputs(document, w, cx) {
                                    return;
                                }
                                let result = o.editor.locate_function_input(document, x);
                                o.complete_edit(result, cx);
                            });
                        }
                    })
                    .into_any_element()
            });
        }
    }
}
