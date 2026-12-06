use super::*;
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    menu::DropdownMenu,
};
use zipzi_sdk::RigEdit;

pub(crate) struct OrderPreview {
    pub context: AuthoringContext,
    pub id: String,
    index: usize,
    pub plan: SkeletalConstraintPlan,
}

#[derive(Clone)]
struct OrderDrag {
    context: AuthoringContext,
    id: String,
    label: String,
}

impl Render for OrderDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().p_1().bg(cx.theme().popover).child(self.label.clone())
    }
}

pub(crate) fn order_row<E: StatefulInteractiveElement + Styled>(
    row: E,
    owner: WeakEntity<EditorView>,
    context: AuthoringContext,
    id: &str,
    label: &str,
    index: usize,
) -> E {
    let drag = OrderDrag {
        context,
        id: id.into(),
        label: label.into(),
    };
    let cleanup = owner.clone();
    let moving = owner.clone();
    row.on_drag(drag, move |drag, _, _, cx| {
        cx.new(|cx| {
            let cleanup = cleanup.clone();
            cx.on_release(move |drag: &mut OrderDrag, cx| {
                _ = cleanup.update(cx, |view, cx| {
                    if view
                        .authoring
                        .constraint_order
                        .as_ref()
                        .is_some_and(|o| o.context == drag.context && o.id == drag.id)
                    {
                        view.authoring.constraint_order = None;
                        view.refresh_constraint_canvas(cx);
                    }
                });
            })
            .detach();
            drag.clone()
        })
    })
    .on_drag_move(move |event: &DragMoveEvent<OrderDrag>, _, cx| {
        if event.bounds.contains(&event.event.position) {
            let drag = event.drag(cx).clone();
            if drag.context == context {
                _ = moving.update(cx, |view, cx| {
                    view.preview_constraint_order(&drag, index, cx)
                });
            }
        }
    })
    .drag_over::<OrderDrag>(|s, _, _, cx| s.border_1().border_color(cx.theme().primary))
    .on_drop(move |drag: &OrderDrag, window, cx| {
        if drag.context != context {
            return;
        }
        _ = owner.update(cx, |view, cx| {
            view.preview_constraint_order(drag, index, cx);
            if let Some(p) = view
                .authoring
                .constraint_order
                .take()
                .filter(|p| p.id == drag.id && p.context == context && p.index == index)
            {
                view.publish_constraint_change(context, &p.plan, window, cx);
            }
        });
    })
}

impl EditorView {
    pub(crate) fn inspected_constraint_overlay<'a>(
        &'a self,
        doc: &zipzi_editor_core::Document,
    ) -> Option<(RigConstraint, Option<&'a SkeletalConstraintPlan>)> {
        let order = self
            .authoring
            .constraint_order
            .as_ref()
            .filter(|p| AuthoringContext::capture(&self.editor) == Some(p.context));
        let id = match order {
            Some(p) => &p.id,
            None => {
                &doc.context()
                    .inspected
                    .as_ref()
                    .filter(|o| o.kind == ObjectKind::RigConstraint)?
                    .id
            }
        };
        Some((
            doc.skeletal_document().skeletal_constraint(id)?.clone(),
            order.map(|p| &p.plan),
        ))
    }

    fn preview_constraint_order(&mut self, drag: &OrderDrag, index: usize, cx: &mut Context<Self>) {
        if AuthoringContext::capture(&self.editor) != Some(drag.context)
            || self
                .authoring
                .constraint_order
                .as_ref()
                .is_some_and(|p| p.context == drag.context && p.id == drag.id && p.index == index)
        {
            return;
        }
        let result = self.editor.document().unwrap().plan_constraint_changes(
            &drag.id,
            "Change constraint solve order",
            vec![RigEdit::MoveConstraint {
                id: drag.id.clone(),
                index: index as u32,
            }],
        );
        self.authoring.constraint_order = result
            .map(|plan| OrderPreview {
                context: drag.context,
                id: drag.id.clone(),
                index,
                plan,
            })
            .map_err(|e| self.set_edit_error(e.to_string(), cx))
            .ok();
        self.refresh_constraint_canvas(cx);
    }

    pub(super) fn publish_constraint_change(
        &mut self,
        context: AuthoringContext,
        plan: &SkeletalConstraintPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.execute_authoring(context, window, cx, |editor, doc| {
            editor.publish_skeletal_constraint(doc, plan)
        });
        self.complete_edit(result.map(|_| ()), cx);
    }

    pub(crate) fn delete_constraint(
        &mut self,
        context: AuthoringContext,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.authoring_menu_feedback(context, None, window, cx) {
            return;
        }
        let doc = self.editor.document().unwrap();
        let model = doc.skeletal_document();
        let Some(record) = model.skeletal_constraint(id) else {
            return;
        };
        let mut refs = Vec::new();
        for skin in model
            .skin_order()
            .iter()
            .filter_map(|s| model.skin_record(s))
        {
            if skin.constraints.iter().flatten().any(|c| c == id) {
                refs.push(format!("{} · {}", t!("skeletal.skin"), skin.skin.name));
            }
        }
        for clip in model.motion_order().iter().filter_map(|m| model.motion(m)) {
            for track in clip.all_tracks().filter(|t| t.targets_constraint(id)) {
                let label = match track {
                    zipzi_core::document::MotionTrackView::Scalar(t) => format!("{:?}", t.channel),
                    _ => t!("skeletal.reset_keys").into_owned(),
                };
                refs.push(format!(
                    "{} · {} ({})",
                    clip.name,
                    label,
                    track.keys().len()
                ));
            }
        }
        let plan = doc.plan_constraint_changes(
            id,
            "Delete skeletal constraint",
            vec![RigEdit::RemoveConstraint {
                id: id.into(),
                remove_references: !refs.is_empty(),
            }],
        );
        let plan = match plan {
            Ok(p) => p,
            Err(e) => {
                self.set_edit_error(e.to_string(), cx);
                return;
            }
        };
        if refs.is_empty() {
            self.publish_constraint_change(context, &plan, window, cx);
            return;
        }
        let title = format!("{} · {}", t!("skeletal.delete_constraint"), record.name);
        let owner = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let plan = plan.clone();
            dialog
                .confirm()
                .title(title.clone())
                .child(refs.join("\n"))
                .ok_text(t!("skeletal.remove_listed"))
                .on_ok(move |_, window, cx| {
                    let owner = owner.clone();
                    let plan = plan.clone();
                    window.defer(cx, move |window, cx| {
                        _ = owner.update(cx, |view, cx| {
                            view.publish_constraint_change(context, &plan, window, cx)
                        });
                    });
                    true
                })
        });
    }
}

pub(crate) const TREE_LINK_WIDTH: f32 = 19.;
pub(crate) const MAX_TREE_LINK_COLUMNS: usize = 5;

fn tree_constraint_refs<'a>(
    index: &'a zipzi_editor_core::ObjectIndex,
    object: &ObjectRef,
) -> impl Iterator<Item = &'a ObjectRef> {
    let mut seen = std::collections::HashSet::new();
    index
        .incoming(object)
        .map(|r| &r.source)
        .filter(move |r| r.kind == ObjectKind::RigConstraint && seen.insert(*r))
}

pub(crate) fn tree_link_columns(
    index: &zipzi_editor_core::ObjectIndex,
    object: &ObjectRef,
    available: usize,
) -> usize {
    tree_constraint_refs(index, object).take(available).count()
}

pub(crate) fn tree_links(
    owner: &Entity<EditorView>,
    object: &ObjectRef,
    disabled: bool,
    columns: usize,
    cx: &App,
) -> Option<AnyElement> {
    use crate::ui::compact;
    struct Link {
        constraint: ObjectRef,
        solver: Solver,
        target: bool,
        label: SharedString,
    }
    let view = owner.read(cx);
    let doc = view.editor.document()?;
    let context = AuthoringContext::capture(&view.editor)?;
    let index = doc.object_index();
    let model = doc.skeletal_document();
    let links: Vec<_> = tree_constraint_refs(&index, object)
        .filter_map(|reference| {
            let c = model.skeletal_constraint(&reference.id)?;
            let solver = Solver::from(&c.kind);
            let (role, target) = if object.kind == ObjectKind::Bone && c.bones.contains(&object.id)
            {
                ("skeletal.driven_by", false)
            } else if c.target == object.id {
                (
                    match solver {
                        Solver::Transform => "skeletal.source_for",
                        Solver::Ik => "skeletal.ik_target_for",
                        Solver::Path => "skeletal.path_target_for",
                        Solver::Physics => return None,
                    },
                    true,
                )
            } else {
                return None;
            };
            Some(Link {
                constraint: reference.clone(),
                solver,
                target,
                label: format!(
                    "{} · {} ({})",
                    t!(role),
                    c.name,
                    crate::properties::constraint_kind_label(&c.kind)
                )
                .into(),
            })
        })
        .collect();
    if links.is_empty() {
        return None;
    }

    let owner = owner.downgrade();
    let open = move |constraint: &ObjectRef, window: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        _ = owner.update(cx, |view, cx| {
            let document = context.editing.document;
            if view.authoring_menu_feedback(context, None, window, cx)
                || view.editor.is_busy()
                || !view.prepare_property_inputs(document, window, cx)
            {
                return;
            }
            let result =
                view.inspect_authoring_object(document, constraint.clone(), false, window, cx);
            if result.is_ok() {
                if view.constraint_draft().is_some() {
                    view.cancel_constraint(cx);
                }
                if let Some(dock) = &view.dock {
                    dock.show(zipzi_editor_core::PanelKind::Constraints, None, window, cx);
                }
                view.defer_authoring_location(
                    document,
                    constraint.clone(),
                    None,
                    false,
                    true,
                    window,
                    cx,
                );
            }
            view.complete_edit(result, cx);
        });
    };
    let button = |id: String| {
        Button::new(SharedString::from(id))
            .ghost()
            .xsmall()
            .size(compact::rem(TREE_LINK_WIDTH))
            .p_0()
            .flex_shrink_0()
            .disabled(disabled)
    };
    let mut group = div().flex().items_center().flex_shrink_0();
    let direct = if links.len() > columns.min(MAX_TREE_LINK_COLUMNS - 1) {
        columns - 1
    } else {
        links.len()
    };
    let mut links = links.into_iter();
    for link in links.by_ref().take(direct) {
        let open = open.clone();
        group = group.child(
            button(format!(
                "tree-constraint-{}-{}",
                object.id, link.constraint.id
            ))
            .child(link.solver.tree_icon(link.target))
            .tooltip(link.label.clone())
            .accessibility_label(link.label)
            .on_click(move |_, window, cx| open(&link.constraint, window, cx)),
        );
    }
    let rest: Vec<_> = links.collect();
    if !rest.is_empty() {
        let label = format!("{} ({})", t!("skeletal.more_constraints"), rest.len());
        group = group.child(
            button(format!("tree-constraints-more-{}", object.id))
                .icon(gpui_kit::assets::IconName::Ellipsis)
                .tooltip(label.clone())
                .accessibility_label(label)
                .dropdown_menu(move |menu, _, _| {
                    rest.iter().fold(menu, |menu, link| {
                        let open = open.clone();
                        let constraint = link.constraint.clone();
                        menu.item(
                            PopupMenuItem::new(link.label.clone())
                                .icon(link.solver.icon())
                                .on_click(move |_, window, cx| open(&constraint, window, cx)),
                        )
                    })
                }),
        );
    }
    Some(group.into_any_element())
}

pub(crate) fn skin_menu(
    owner: WeakEntity<EditorView>,
    doc: &zipzi_editor_core::Document,
    context: AuthoringContext,
    id: &str,
    disabled: bool,
) -> impl IntoElement {
    let model = doc.skeletal_document();
    let id = id.to_owned();
    let required = model
        .skeletal_constraint(&id)
        .is_some_and(|c| c.skin_required);
    let skins: Vec<_> = model
        .skin_order()
        .iter()
        .filter_map(|k| model.skin_record(k))
        .map(|s| {
            (
                s.skin.id.clone(),
                s.skin.name.clone(),
                s.constraints.iter().flatten().any(|c| c == &id),
            )
        })
        .collect();
    Button::new("constraint-skins")
        .xsmall()
        .disabled(disabled)
        .label(t!(if required {
            "skeletal.specific_skins"
        } else {
            "skeletal.all_skins"
        }))
        .dropdown_menu(move |mut menu, _, _| {
            let options = std::iter::once((None, t!("skeletal.all_skins").into_owned(), !required))
                .chain(skins.iter().map(|(key, label, member)| {
                    (Some(key.clone()), label.clone(), required && *member)
                }));
            for (key, label, checked) in options {
                let owner = owner.clone();
                let id = id.clone();
                menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                    move |_, window, cx| {
                        _ = owner.update(cx, |view, cx| {
                            if view.authoring_menu_feedback(context, None, window, cx) {
                                return;
                            }
                            let doc = view.editor.document().unwrap();
                            let model = doc.skeletal_document();
                            let Some(mut record) = model.skeletal_constraint(&id).cloned() else {
                                return;
                            };
                            let was_required = record.skin_required;
                            record.skin_required = key.is_some();
                            let mut edits = vec![RigEdit::PutConstraint { constraint: record }];
                            for s in model
                                .skin_order()
                                .iter()
                                .filter_map(|s| model.skin_record(s))
                            {
                                let mut members = s.constraints.clone().unwrap_or_default();
                                let member = members.contains(&id);
                                let want = match key.as_ref() {
                                    None => false,
                                    Some(key) if key == &s.skin.id => !was_required || !member,
                                    Some(_) => was_required && member,
                                };
                                if want != member {
                                    if want {
                                        members.push(id.clone());
                                    } else {
                                        members.retain(|c| c != &id);
                                    }
                                    edits.push(RigEdit::SetSkinActivation {
                                        skin: s.skin.id.clone(),
                                        bones: s.bones.clone().unwrap_or_default(),
                                        constraints: members,
                                    });
                                }
                            }
                            match doc.plan_constraint_changes(
                                &id,
                                "Edit constraint skin activation",
                                edits,
                            ) {
                                Ok(p) => view.publish_constraint_change(context, &p, window, cx),
                                Err(e) => view.set_edit_error(e.to_string(), cx),
                            }
                        });
                    },
                ));
            }
            menu
        })
}
