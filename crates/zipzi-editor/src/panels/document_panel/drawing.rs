//! The pose supplies the row order. Each edit targets the object that owns the priority.
use super::*;
use crate::panels::group_header;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
};
use zipzi_core::evaluation::{DrawingMember, EvaluationModel};
use zipzi_editor_core::{Document, WorkspaceKind};

#[derive(Clone)]
struct OrderDrag {
    document: DocumentId,
    context: Option<AuthoringContext>,
    preview: u64,
    group: usize,
    member: DrawingMember,
    object: ObjectRef,
    label: String,
}

impl Render for OrderDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .shadow_md()
            .bg(cx.theme().popover)
            .child(self.label.clone())
    }
}

impl DocumentPanel {
    pub(super) fn drawing_rows(
        &mut self,
        doc: &Document,
        model: &zipzi_core::state::DocumentState,
        frame: &zipzi_core::DrawableFrame,
        index: &ObjectIndex,
        document: DocumentId,
        selected: Option<&ObjectRef>,
        modeling: bool,
        disabled: bool,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Ok(layout) = EvaluationModel::prepared_evaluation(model) else {
            return vec![];
        };
        if self.drawing_document != Some(document) {
            self.collapsed_draw_groups.clear();
            self.drawing_document = Some(document);
        }
        let owner_of = |object: &ObjectRef| doc.draw_order_owner(object);
        let selected = selected.map(owner_of);
        if let Some((id, object)) = &mut self.location
            && *id == document
        {
            *object = owner_of(object);
            // Reveal the complete path in the drawing hierarchy, including explicit groups.
            let id = model.rig().and_then(|rig| rig.slot_part(&object.id));
            if let Some(id) = id {
                self.collapsed_draw_groups.remove(id);
            }
            let mut next = if object.kind == ObjectKind::Slot {
                id.and_then(|id| index.draw_group(id))
            } else {
                index.draw_group(&object.id)
            };
            while let Some(group) = next {
                self.collapsed_draw_groups.remove(&group.id);
                next = index.draw_group(&group.id);
            }
        }
        let mut pending = Vec::new();
        let mut rows = Vec::new();
        let extend = |pending: &mut Vec<_>, group, depth| {
            pending.extend(
                layout
                    .drawing_members(group, frame)
                    .into_iter()
                    .rev()
                    .map(|(member, value)| (group, member, value, depth)),
            );
        };
        extend(&mut pending, 0, 0);
        let context = self
            .owner
            .upgrade()
            .and_then(|view| AuthoringContext::capture(&view.read(cx).editor));
        let preview = doc.preview_revision();
        let states = modeling.then(|| doc.object_state_index());
        while let Some((group, member, value, depth)) = pending.pop() {
            let (object, detail, child) = match member {
                DrawingMember::Mesh(i) => {
                    let Some(mesh) = frame.drawables.get(i) else {
                        continue;
                    };
                    (
                        ObjectRef::new(ObjectKind::Mesh, &mesh.id),
                        t!("editor.tree_type_mesh").into_owned(),
                        None,
                    )
                }
                DrawingMember::Slot(i) => {
                    let Some(rig) = model.rig() else { continue };
                    let Some(slot) = rig.slots.get(i) else {
                        continue;
                    };
                    let name = frame
                        .slot_members
                        .get(i)
                        .copied()
                        .flatten()
                        .and_then(|a| slot.members.get(a))
                        .map(|a| a.name())
                        .filter(|name| !name.is_empty());
                    let content = name
                        .map(str::to_owned)
                        .unwrap_or_else(|| t!("skeletal.empty_slot").into_owned());
                    (
                        ObjectRef::new(ObjectKind::Slot, &slot.id),
                        format!("{} · {content}", t!("skeletal.slot")),
                        None,
                    )
                }
                DrawingMember::Group { part, group } => {
                    let id = layout.drawing_part_id(part);
                    let detail = if model.offscreen_for_part(id).is_some() {
                        t!("properties.offscreen_drawing")
                    } else {
                        t!("editor.drawing_group")
                    };
                    (
                        ObjectRef::new(ObjectKind::Part, id),
                        detail.into_owned(),
                        Some(group),
                    )
                }
            };
            let expanded = !self.collapsed_draw_groups.contains(&object.id);
            if let Some(group) = child.filter(|_| expanded) {
                extend(&mut pending, group, depth + 1);
            }
            self.track_object_row(document, &object);
            let active = selected.as_ref() == Some(&object);
            let name = index.name(&object).to_owned();
            let key = format!("draw-order-{}", object.id);
            let label = object.clone();
            let owner = self.owner.clone();
            let edit = object.clone();
            let editable = !disabled
                && states
                    .as_ref()
                    .is_some_and(|states| !states.is_locked(&object))
                && ((model.binding_for_mesh(&object.id).is_none()
                    && model.binding_for_scene(&object.id).is_none()
                    && model.blend_bindings_for_target(&object.id).next().is_none())
                    || doc.drawing_priority(&object).is_some());
            let mut row = group_header::item_style(
                div().id(SharedString::from(key.clone())),
                active,
                false,
                disabled,
                cx,
            )
            .flex_shrink_0()
            .pl(group_header::left_padding(depth))
            .aria_selected(active)
            .aria_label(name.clone())
            .test_support();
            if child.is_some() {
                let id = object.id.clone();
                row = row.child(
                    Button::new(SharedString::from(format!("{key}-fold")))
                        .ghost()
                        .xsmall()
                        .icon(if expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .accessibility_label(name.clone())
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            if !panel.collapsed_draw_groups.remove(&id) {
                                panel.collapsed_draw_groups.insert(id.clone());
                            }
                            cx.notify();
                        })),
                );
            }
            let drag = OrderDrag {
                document,
                context,
                preview,
                group,
                member,
                object,
                label: name.clone(),
            };
            let drop_owner = self.owner.clone();
            let name_cell = div()
                .id(SharedString::from(format!("{key}-name")))
                .flex_1()
                .min_w_0()
                .truncate()
                .test_support()
                .child(name.clone())
                .when(editable, |el| {
                    el.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                })
                .on_click(cx.listener(move |panel, _, window, cx| {
                    panel.run(document, EditorCommand::Navigate(label.clone()), window, cx);
                }));
            let accepts = move |drag: &OrderDrag| {
                drag.document == document
                    && drag.context == context
                    && drag.preview == preview
                    && drag.group == group
                    && drag.member != member
            };
            rows.push(
                row.when(modeling && !disabled, |el| {
                    el.can_drop(move |payload, _, _| {
                        payload.downcast_ref::<OrderDrag>().is_some_and(accepts)
                    })
                    .drag_over::<OrderDrag>(move |style, drag, _, cx| {
                        if accepts(drag) {
                            style.border_color(cx.theme().primary)
                        } else {
                            style
                        }
                    })
                    .on_drop(move |drag: &OrderDrag, window, cx| {
                        let _ = drop_owner.update(cx, |view, cx| {
                            if view.editor.workspace() != WorkspaceKind::Modeling
                                || !view.prepare_property_inputs(document, window, cx)
                            {
                                return;
                            }
                            let result = (|| {
                                let doc =
                                    order_target(view, drag.document, drag.context, drag.preview)?;
                                let model = doc.skeletal_document();
                                let frame = view
                                    .editor
                                    .evaluated_frame()
                                    .ok_or_else(|| anyhow::anyhow!("Drawing pose changed"))?;
                                let value = EvaluationModel::prepared_evaluation(&model)
                                    .map_err(|s| anyhow::anyhow!("{s}"))?
                                    .priority_for_move(group, &frame, drag.member, member)
                                    .ok_or_else(|| {
                                        anyhow::anyhow!("{}", t!("editor.draw_order_no_gap"))
                                    })?;
                                apply_draw_order(view, document, drag.object.clone(), value)
                            })();
                            view.complete_edit(result, cx);
                        });
                    })
                })
                .child(name_cell)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail),
                )
                .when(modeling, |row| {
                    row.child(
                        Button::new(SharedString::from(format!("{key}-value")))
                            .ghost()
                            .xsmall()
                            .disabled(!editable)
                            .accessibility_label(format!(
                                "{} · {name}",
                                t!("properties.draw_order")
                            ))
                            .label(value.to_string())
                            .on_click(move |_, window, cx| {
                                edit_draw_order(&owner, document, &edit, value, window, cx)
                            }),
                    )
                })
                .when(!modeling, |row| {
                    row.child(
                        div()
                            .px_1()
                            .text_color(cx.theme().muted_foreground)
                            .child(value.to_string()),
                    )
                })
                .into_any_element(),
            );
        }
        rows
    }
}

fn order_target(
    view: &EditorView,
    document: DocumentId,
    context: Option<AuthoringContext>,
    preview: u64,
) -> anyhow::Result<&Document> {
    anyhow::ensure!(
        view.editor.workspace() == WorkspaceKind::Modeling
            && view.editor.active_id() == Some(document)
            && AuthoringContext::capture(&view.editor) == context,
        "Drawing order target changed"
    );
    let doc = view
        .editor
        .document()
        .ok_or_else(|| anyhow::anyhow!("Document closed"))?;
    anyhow::ensure!(preview == doc.preview_revision(), "Drawing pose changed");
    Ok(doc)
}

fn apply_draw_order(
    view: &mut EditorView,
    document: DocumentId,
    object: ObjectRef,
    value: i32,
) -> anyhow::Result<()> {
    let target = view
        .editor
        .document()
        .and_then(|doc| doc.drawing_priority(&object))
        .ok_or_else(|| anyhow::anyhow!("Drawing priority is unavailable at this pose"))?;
    let patch = target.patch(f64::from(value))?;
    view.editor.execute_for(
        document,
        EditorCommand::SetObjectProperties {
            object: target.object,
            patch,
        },
    )
}

fn edit_draw_order(
    owner: &WeakEntity<EditorView>,
    document: DocumentId,
    object: &ObjectRef,
    value: i32,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = owner.upgrade() else {
        return;
    };
    if entity.read(cx).editor.workspace() != WorkspaceKind::Modeling
        || !entity.update(cx, |v, cx| v.prepare_property_inputs(document, window, cx))
    {
        return;
    }
    let editor = &entity.read(cx).editor;
    let Some(doc) = editor
        .document()
        .filter(|_| editor.active_id() == Some(document))
    else {
        return;
    };
    let context = AuthoringContext::capture(editor);
    let preview = doc.preview_revision();
    let title = format!(
        "{} · {}",
        t!("properties.draw_order"),
        doc.object_index().name(object)
    );
    let object = object.clone();
    let input = cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()));
    let owner = owner.clone();
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let owner = owner.clone();
        let object = object.clone();
        let input = input.clone();
        dialog
            .confirm()
            .title(title.clone())
            .child(Input::new(&input).id("draw-order-value"))
            .on_ok(move |_, window, cx| {
                let Ok(value) = input.read(cx).value().trim().parse::<i32>() else {
                    return false;
                };
                let object = object.clone();
                let owner = owner.clone();
                window.defer(cx, move |_, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        let result = order_target(view, document, context, preview)
                            .map(|_| ())
                            .and_then(|_| apply_draw_order(view, document, object, value));
                        view.complete_edit(result, cx);
                    });
                });
                true
            })
    });
}
