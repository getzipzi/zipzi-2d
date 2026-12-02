use super::*;
use gpui_kit::component::{Disableable, Sizable, button::Button};

pub(crate) fn draft_form(
    d: &ConstraintDraft,
    doc: &zipzi_editor_core::Document,
    owner: WeakEntity<EditorView>,
) -> AnyElement {
    let model = doc.skeletal_document();
    let index = doc.object_index();
    let button =
        |id: &'static str,
         label: SharedString,
         action: fn(&mut EditorView, &mut Window, &mut Context<EditorView>)| {
            let owner = owner.clone();
            Button::new(id)
                .small()
                .label(label)
                .on_click(move |_, window, cx| {
                    _ = owner.update(cx, |view, cx| action(view, window, cx));
                })
        };
    let mut form = div()
        .id("constraint-draft")
        .overflow_y_scroll()
        .flex_1()
        .p_2()
        .flex()
        .flex_col()
        .gap_2()
        .child(d.record.name.clone())
        .child(t!("skeletal.driven_bones"));
    for (position, id) in d.record.bones.iter().enumerate() {
        let mut row = div().flex().items_center().gap_1().child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(index.name(&ObjectRef::new(ObjectKind::Bone, id)).to_owned()),
        );
        if d.step == Step::Bones
            && matches!(
                d.record.kind,
                ConstraintKind::Transform { .. } | ConstraintKind::Path { .. }
            )
        {
            use gpui_kit::assets::IconName;
            for (offset, icon, label) in [
                (-1isize, IconName::ChevronUp, t!("skeletal.earlier_bone")),
                (1, IconName::ChevronDown, t!("skeletal.later_bone")),
            ] {
                let owner = owner.clone();
                let id = id.clone();
                row = row.child(
                    Button::new(SharedString::from(format!("constraint-bone-{id}-{offset}")))
                        .xsmall()
                        .icon(icon)
                        .tooltip(label.clone())
                        .accessibility_label(label)
                        .disabled(
                            position
                                .checked_add_signed(offset)
                                .is_none_or(|to| to >= d.record.bones.len()),
                        )
                        .on_click(move |_, _, cx| {
                            _ = owner.update(cx, |view, cx| {
                                view.update_constraint(cx, |d, _| {
                                    if let Some(from) =
                                        d.record.bones.iter().position(|bone| bone == &id)
                                        && let Some(to) = from
                                            .checked_add_signed(offset)
                                            .filter(|to| *to < d.record.bones.len())
                                    {
                                        d.record.bones.swap(from, to);
                                    }
                                    Ok(())
                                })
                            });
                        }),
                );
            }
        }
        form = form.child(row);
    }
    if d.step == Step::Bones {
        form = form.child(t!("skeletal.pick_bones"));
    } else {
        form = form.child(button(
            "constraint-bones",
            t!("skeletal.change_bones").into(),
            |view, _, cx| {
                view.update_constraint(cx, |d, _| {
                    d.prior_bones = Some(d.record.bones.clone());
                    d.preview = None;
                    d.step = Step::Bones;
                    Ok(())
                });
            },
        ));
    }
    if matches!(d.record.kind, ConstraintKind::Ik { .. })
        && d.record.bones.len() == 1
        && model
            .bone(&d.record.bones[0])
            .and_then(|b| b.parent_id.as_ref())
            .is_some()
    {
        form = form.child(button(
            "constraint-add-parent",
            t!("skeletal.add_parent").into(),
            |view, _, cx| {
                view.update_constraint(cx, |d, doc| {
                    let model = doc.skeletal_document();
                    let parent = model
                        .bone(&d.record.bones[0])
                        .and_then(|b| b.parent_id.clone())
                        .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.ik_chain")))?;
                    d.record.bones.insert(0, parent);
                    d.prepare(doc)?;
                    d.prior_bones = None;
                    Ok(())
                });
            },
        ));
    }
    if d.step == Step::Target {
        form = form.child(t!(match d.record.kind {
            ConstraintKind::Path { .. } => "skeletal.pick_slot",
            ConstraintKind::Transform { .. } => "skeletal.pick_source",
            _ => "skeletal.pick_ik",
        }));
    } else if d.step == Step::Review && !matches!(d.record.kind, ConstraintKind::Physics(_)) {
        let target = match d.control {
            Some(IkControlPosition::ChainTip) => t!("skeletal.at_tip").into_owned(),
            Some(IkControlPosition::Model([x, y])) => format!("({x:.2}, {y:.2})"),
            None => index
                .name(&ObjectRef::new(
                    if matches!(d.record.kind, ConstraintKind::Path { .. }) {
                        ObjectKind::Slot
                    } else {
                        ObjectKind::Bone
                    },
                    &d.record.target,
                ))
                .to_owned(),
        };
        form = form
            .child(t!(
                if matches!(d.record.kind, ConstraintKind::Transform { .. }) {
                    "skeletal.source_bone"
                } else {
                    "skeletal.constraint_target"
                }
            ))
            .child(target);
        if matches!(d.record.kind, ConstraintKind::Path { .. }) {
            let path = d
                .preview
                .as_ref()
                .and_then(|p| p.active_path_name.as_deref());
            form = form.child(path.map_or_else(
                || t!("skeletal.slot_without_path").into_owned(),
                |s| format!("{} · {s}", t!("skeletal.active_path")),
            ));
        }
        form = form.child(button(
            "constraint-target",
            t!("skeletal.change_target").into(),
            |view, _, cx| {
                view.update_constraint(cx, |d, _| {
                    d.preview = None;
                    d.step = Step::Target;
                    Ok(())
                });
            },
        ));
    }
    if d.step == Step::Review {
        if d.control.is_some() {
            let parent = model
                .bone(&d.record.bones[0])
                .and_then(|b| b.parent_id.as_deref())
                .and_then(|id| model.bone(id))
                .map_or("—", |b| &b.name);
            form = form.child(format!(
                "{} target · {} {parent}",
                d.record.name,
                t!("skeletal.parent_label")
            ));
        }
        if matches!(d.record.kind, ConstraintKind::Ik { .. }) && d.record.bones.len() == 2 {
            form = form.child(button(
                "constraint-flip",
                t!("skeletal.flip_bend").into(),
                |view, _, cx| {
                    view.update_constraint(cx, |d, doc| {
                        let bend = d
                            .preview
                            .as_ref()
                            .and_then(|p| p.record())
                            .and_then(|c| c.setup.get(&ConstraintChannel::BendPositive))
                            .copied()
                            .unwrap_or(1.);
                        d.record.setup.insert(
                            ConstraintChannel::BendPositive,
                            if bend == 0. { 1. } else { 0. },
                        );
                        d.prepare(doc)
                    });
                },
            ));
        }
        if let ConstraintKind::Transform { mappings, .. } = &d.record.kind {
            form = form.child(super::mapping::editor(mappings, owner.clone()));
        }
    }
    if let Some(error) = &d.error {
        form = form.child(error.clone());
    }
    if d.step != Step::Target {
        form = form.child(
            button(
                "constraint-next",
                t!(if d.step == Step::Bones {
                    "skeletal.finish_bones"
                } else if d.creating {
                    "skeletal.create_constraint"
                } else {
                    "skeletal.apply_constraint"
                })
                .into(),
                EditorView::constraint_next,
            )
            .disabled(d.step == Step::Review && d.preview.is_none()),
        );
    }
    form.child(button(
        "constraint-cancel",
        t!("skeletal.cancel_constraint").into(),
        |v, _, cx| v.cancel_constraint(cx),
    ))
    .into_any_element()
}
