use super::*;
use gpui_kit::component::{Disableable, Sizable, button::Button};

pub(crate) fn draft_form(
    d: &ConstraintDraft,
    doc: &zipzi_editor_core::Document,
    owner: WeakEntity<EditorView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let model = doc.skeletal_document();
    use super::fields::{FieldTarget, Reference, reference_row};
    use crate::ui::compact;
    let target = FieldTarget::new(d.context, &d.record, true);
    let button =
        |id: &'static str,
         label: SharedString,
         action: fn(&mut EditorView, &mut Window, &mut Context<EditorView>)| {
            let owner = owner.clone();
            Button::new(id)
                .xsmall()
                .label(label)
                .on_click(move |_, window, cx| {
                    _ = owner.update(cx, |view, cx| action(view, window, cx));
                })
        };
    let mut form = div()
        .id("constraint-draft")
        .overflow_y_scroll()
        .min_h_0()
        .flex_1()
        .p(compact::rem(compact::PADDING))
        .flex()
        .flex_col()
        .gap(compact::rem(compact::GAP));
    let header = crate::ui::object_identity::render_title(
        "property",
        d.record.name.clone(),
        t!("skeletal.constraints").into(),
        false,
        cx,
    );
    if d.sketching() {
        return div()
            .flex()
            .flex_col()
            .min_h_0()
            .child(header)
            .child(
                form.child(t!("skeletal.draw_path_hint"))
                    .children(d.error.clone())
                    .child(button(
                        "constraint-finish-path",
                        t!("skeletal.finish_path").into(),
                        EditorView::constraint_next,
                    ))
                    .child(button(
                        "constraint-cancel-path",
                        t!("skeletal.cancel_constraint").into(),
                        |v, _, cx| v.cancel_constraint(cx),
                    )),
            )
            .into_any_element();
    }
    for i in 0..d.record.bones.len().max(1) {
        form = form.child(reference_row(
            Reference::Bone(i),
            &target,
            doc,
            owner.clone(),
            None,
            false,
            window,
            cx,
        ));
    }
    if !matches!(d.record.kind, ConstraintKind::Physics(_)) {
        let provisional = match d.control {
            Some(IkControlPosition::ChainTip) => Some(t!("skeletal.at_tip").into_owned()),
            Some(IkControlPosition::Model([x, y])) => Some(format!("({x:.2}, {y:.2})")),
            None => d
                .new_slot
                .as_ref()
                .filter(|(id, ..)| id == &d.record.target)
                .map(|_| format!("{} slot", d.record.name)),
        };
        form = form.child(reference_row(
            Reference::Target,
            &target,
            doc,
            owner.clone(),
            provisional,
            false,
            window,
            cx,
        ));
    }
    let mut actions = div().flex().flex_wrap().gap(compact::rem(compact::GAP));
    if matches!(d.record.kind, ConstraintKind::Ik { .. })
        && d.record.bones.len() == 1
        && model
            .bone(&d.record.bones[0])
            .and_then(|b| b.parent_id.as_ref())
            .is_some()
    {
        actions = actions.child(button(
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
        if matches!(d.record.kind, ConstraintKind::Path { .. }) && model.slot_order().is_empty() {
            form = form.child(button(
                "constraint-new-slot",
                t!("skeletal.new_path_slot").into(),
                |v, _, cx| {
                    v.update_constraint(cx, |d, doc| {
                        let model = doc.skeletal_document();
                        let first = model
                            .bone(&d.record.bones[0])
                            .ok_or_else(|| anyhow::anyhow!("{}", t!("skeletal.pick_bones")))?;
                        let bone = first.parent_id.clone().unwrap_or_else(|| first.id.clone());
                        let id = uuid::Uuid::new_v4().to_string();
                        d.new_slot = Some((id.clone(), bone, uuid::Uuid::new_v4().to_string()));
                        d.record.target = id;
                        d.prepare(doc)
                    });
                },
            ));
        }
    } else if d.step == Step::Review && !matches!(d.record.kind, ConstraintKind::Physics(_)) {
        if matches!(d.record.kind, ConstraintKind::Path { .. }) {
            let path = d
                .preview
                .as_ref()
                .and_then(|p| p.active_path_name.as_deref());
            if d.path_edits.is_empty() {
                form = form.child(button(
                    "constraint-new-path",
                    t!("skeletal.new_path").into(),
                    |v, _, cx| v.start_path_sketch(true, cx),
                ));
                if path.is_some() {
                    form = form.child(button(
                        "constraint-edit-path",
                        t!("skeletal.edit_path").into(),
                        |v, _, cx| v.start_path_sketch(false, cx),
                    ));
                }
            } else {
                for edit in &d.path_edits {
                    if let zipzi_sdk::RigEdit::SetSkinMapping { skin, .. } = edit {
                        let name = model.skin(skin).map_or("Default", |s| s.name.as_str());
                        form = form.child(format!(
                            "{} · {} path → {name}",
                            t!("skeletal.path_mapping"),
                            d.record.name
                        ));
                    }
                }
            }
            form = form.child(path.map_or_else(
                || t!("skeletal.slot_without_path").into_owned(),
                |s| format!("{} · {s}", t!("skeletal.active_path")),
            ));
        }
    }
    if d.step == Step::Review {
        if matches!(d.record.kind, ConstraintKind::Ik { .. }) && d.record.bones.len() == 2 {
            actions = actions.child(button(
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
            form = form.child(super::mapping::editor(mappings, owner.clone(), cx));
        }
    }
    if matches!(d.record.kind, ConstraintKind::Physics(_))
        && d.record
            .bones
            .first()
            .and_then(|id| model.bone(id))
            .is_some_and(|b| b.length == 0.)
    {
        form = form.child(t!("skeletal.zero_physics"));
    }
    if let Some(error) = &d.error {
        form = form.child(error.clone());
    }
    form = form.child(actions);
    let mut footer = div()
        .p(compact::rem(compact::PADDING))
        .flex()
        .flex_shrink_0()
        .flex_wrap()
        .gap_1();
    if d.step != Step::Target {
        footer = footer.child(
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
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(header)
        .child(form)
        .child(footer.child(button(
            "constraint-cancel",
            t!("skeletal.cancel_constraint").into(),
            |v, _, cx| v.cancel_constraint(cx),
        )))
        .into_any_element()
}
