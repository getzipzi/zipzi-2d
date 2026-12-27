//! Review ordinary shapes inline. Every toggle replaces the draft being reviewed.
use super::{parameter_axis::ParameterReview, *};
use zipzi_editor_core::{
    ParameterTimelineSource, SamplingAction as A, SamplingPlan, SamplingTarget,
};

pub(super) struct Sampling {
    pub source: ParameterTimelineSource,
    rows: Vec<SamplingTarget>,
    selected: Vec<bool>,
    action: A,
    plan: Result<SamplingPlan, String>,
}
impl FunctionEditor {
    pub(super) fn sampling_button(
        &self,
        source: ParameterTimelineSource,
        cx: &Context<Self>,
    ) -> Button {
        let label = format!(
            "{} · {}",
            t!("timeline.ordinary_shape"),
            t!("timeline.sampling")
        );
        let available = self.owner.upgrade().is_some_and(|o| {
            let editor = &o.read(cx).editor;
            !editor.read_only_preview()
                && editor.workspace_selection().iter().any(|o| {
                    matches!(
                        o.kind,
                        zipzi_editor_core::ObjectKind::Mesh
                            | zipzi_editor_core::ObjectKind::Part
                            | zipzi_editor_core::ObjectKind::Bone
                            | zipzi_editor_core::ObjectKind::Deformer
                    )
                })
        });
        super::add::side_action("grid-add-shape")
            .label(label.clone())
            .disabled(!available)
            .tooltip(if available {
                label.into()
            } else {
                t!("timeline.sampling_select")
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.target(cx).is_none()
                    || this.axis_drag.is_some()
                    || this.interaction.is_some()
                {
                    return;
                }
                let Some(owner) = this.owner.upgrade() else {
                    return;
                };
                let Some(doc) = owner.read(cx).editor.document() else {
                    return;
                };
                let rows = doc.sampling_targets();
                let selected = rows
                    .iter()
                    .map(|r| {
                        r.binding.is_some()
                            || !rows
                                .iter()
                                .any(|other| other.target == r.target && other.binding.is_some())
                    })
                    .collect();
                this.review_sampling(source, rows, selected, A::Current, cx);
            }))
    }

    fn review_sampling(
        &mut self,
        source: ParameterTimelineSource,
        rows: Vec<SamplingTarget>,
        selected: Vec<bool>,
        action: A,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let Some(doc) = owner.read(cx).editor.document() else {
            return;
        };
        if !doc
            .parameter_timeline()
            .is_some_and(|v| v.source() == source)
        {
            return;
        }
        let targets = rows
            .iter()
            .zip(&selected)
            .filter(|(_, on)| **on)
            .map(|(r, _)| r.clone())
            .collect::<Vec<_>>();
        let plan = if rows.is_empty() {
            Err(t!("timeline.sampling_select").into_owned())
        } else if targets.is_empty() {
            Err(t!("timeline.sampling_none").into_owned())
        } else {
            doc.plan_sampling_rows(source, &targets, action)
                .map_err(|e| e.to_string())
                .and_then(|p| {
                    if p.will_change() {
                        Ok(p)
                    } else {
                        Err(t!("timeline.sampling_same").into_owned())
                    }
                })
        };
        self.parameter_review = Some(Rc::new(ParameterReview::Sampling(Sampling {
            source,
            rows,
            selected,
            action,
            plan,
        })));
        cx.notify();
    }

    pub(super) fn sampling_strip(
        &self,
        s: &Sampling,
        review: &Rc<ParameterReview>,
        document: DocumentId,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut actions = super::add::tool_group();
        let mut rows = super::add::tool_group();
        let cursor = self
            .owner
            .upgrade()
            .and_then(|o| o.read(cx).editor.document()?.parameter_timeline())
            .unwrap()
            .cursor;
        let included = || {
            s.rows
                .iter()
                .zip(&s.selected)
                .filter(|(_, on)| **on)
                .map(|(r, _)| r)
        };
        for (action, id, label) in [
            (
                A::Current,
                "sampling-current",
                t!("timeline.sampling_current"),
            ),
            (
                A::Endpoints,
                "sampling-endpoints",
                t!("timeline.sampling_endpoints"),
            ),
            (A::Three, "sampling-three", t!("timeline.sampling_three")),
            (
                A::KeepSlice,
                "sampling-slice",
                t!("timeline.sampling_slice"),
            ),
            (
                A::Resample,
                "sampling-resample",
                t!("timeline.sampling_resample"),
            ),
        ] {
            let current = review.clone();
            let unavailable = match action {
                A::KeepSlice => included().any(|r| !r.samples.contains(&cursor)),
                A::Resample => included().any(|r| r.samples.is_empty()),
                _ => false,
            };
            actions = actions.child(
                compact::header_button(compact::toggle(Button::new(id), s.action == action))
                    .label(label)
                    .disabled(unavailable)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this
                            .parameter_review
                            .as_ref()
                            .is_some_and(|p| Rc::ptr_eq(p, &current))
                            && let ParameterReview::Sampling(s) = current.as_ref()
                        {
                            this.review_sampling(
                                s.source,
                                s.rows.clone(),
                                s.selected.clone(),
                                action,
                                cx,
                            );
                        }
                    })),
            );
        }
        for (index, row) in s.rows.iter().enumerate() {
            let kind = if row.binding.is_none() {
                t!("timeline.sampling_new")
            } else if row.samples.is_empty() {
                t!("timeline.sampling_axis")
            } else {
                t!("timeline.sampling_existing")
            };
            let mut text = format!("{} · {kind}", row.name);
            if let Ok(plan) = &s.plan
                && let Some(change) = plan.changes().iter().find(|c| {
                    c.row.target == row.target
                        && c.row.binding == row.binding
                        && row.properties.iter().all(|p| c.row.properties.contains(p))
                })
            {
                text.push_str(&format!("  {} → {}", row.before, change.after));
                if !change.values.is_empty() {
                    text.push_str(&format!(
                        "  [{}]",
                        change
                            .values
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
            let current = review.clone();
            rows = rows.child(
                compact::header_button(compact::toggle(
                    Button::new(SharedString::from(format!(
                        "sampling-target-{}",
                        row.binding
                            .as_ref()
                            .map(|b| b.id.clone())
                            .unwrap_or_else(|| row
                                .properties
                                .first()
                                .and_then(|k| k.shape_field())
                                .map_or_else(
                                    || row.target.id.clone(),
                                    |field| format!("{}-{field}", row.target.id)
                                ))
                    ))),
                    s.selected[index],
                ))
                .when(s.selected[index], |b| b.icon(IconName::Check))
                .label(text)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this
                        .parameter_review
                        .as_ref()
                        .is_some_and(|p| Rc::ptr_eq(p, &current))
                        && let ParameterReview::Sampling(s) = current.as_ref()
                    {
                        let mut selected = s.selected.clone();
                        selected[index] = !selected[index];
                        this.review_sampling(s.source, s.rows.clone(), selected, s.action, cx);
                    }
                })),
            );
        }
        let current = review.clone();
        let cancel = Button::new("sampling-cancel")
            .small()
            .label(t!("project.cancel"))
            .on_click(cx.listener(|this, _, w, cx| {
                this.dismiss_add(w, cx);
            }));
        let apply = Button::new("sampling-apply")
            .small()
            .primary()
            .label(t!("timeline.sampling_apply"))
            .disabled(s.plan.is_err())
            .on_click(cx.listener(move |this, _, w, cx| {
                if this.target(cx).is_none()
                    || !this
                        .parameter_review
                        .as_ref()
                        .is_some_and(|p| Rc::ptr_eq(p, &current))
                {
                    return;
                }
                let ParameterReview::Sampling(s) = current.as_ref() else {
                    return;
                };
                let Ok(plan) = &s.plan else { return };
                this.dismiss_add(w, cx);
                let _ = this.owner.update(cx, |o, cx| {
                    let result = o.editor.execute_parameter_sampling(document, plan);
                    o.complete_edit(result, cx);
                });
            }));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .child(t!("timeline.sampling"))
            .child(actions.flex_wrap())
            .child(
                div()
                    .id("sampling-targets")
                    .max_h(compact::rem(210.))
                    .overflow_y_scroll()
                    .child(rows.flex_col().items_start().w_full()),
            )
            .when_some(s.plan.as_ref().err(), |strip, error| {
                strip.child(
                    div()
                        .px_2()
                        .text_color(cx.theme().muted_foreground)
                        .child(error.clone()),
                )
            })
            .child(
                super::add::tool_group()
                    .justify_end()
                    .child(cancel)
                    .child(apply),
            )
            .into_any_element()
    }
}
