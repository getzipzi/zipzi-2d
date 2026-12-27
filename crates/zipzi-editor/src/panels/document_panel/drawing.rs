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
use zipzi_editor_core::Document;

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

#[derive(Default)]
pub(super) struct DrawOrderPanel {
    pub(super) collapsed: std::collections::HashSet<String>,
    document: Option<DocumentId>,
    projection: Option<DrawingProjection>,
    scroll: UniformListScrollHandle,
}

struct DrawingProjection {
    frame: std::sync::Arc<zipzi_core::DrawableFrame>,
    model: zipzi_core::state::ContentId,
    collapsed: std::collections::HashSet<String>,
    rows: std::sync::Arc<[DrawingRow]>,
}

struct DrawingRow {
    object: ObjectRef,
    detail: DrawingDetail,
    child: Option<usize>,
    group: usize,
    member: DrawingMember,
    value: i32,
    depth: usize,
    expanded: bool,
}

enum DrawingDetail {
    Mesh,
    Slot(Option<String>),
    Group { offscreen: bool },
}

impl DrawingDetail {
    fn text(&self) -> String {
        match self {
            Self::Mesh => t!("editor.tree_type_mesh").into_owned(),
            Self::Slot(name) => format!(
                "{} · {}",
                t!("skeletal.slot"),
                name.clone()
                    .unwrap_or_else(|| t!("skeletal.empty_slot").into_owned())
            ),
            Self::Group { offscreen: true } => t!("properties.offscreen_drawing").into_owned(),
            Self::Group { offscreen: false } => t!("editor.drawing_group").into_owned(),
        }
    }
}

impl DocumentPanel {
    pub(super) fn drawing_selection(editor: &zipzi_editor_core::Editor) -> Option<&ObjectRef> {
        if editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling) {
            editor.document()?.context().selection.as_ref()
        } else {
            editor.workspace_selection().first()
        }
    }

    fn drawing_target(&self, cx: &App) -> Option<(DocumentId, ObjectRef)> {
        let owner = self.owner.upgrade()?;
        let editor = &owner.read(cx).editor;
        let doc = editor.document()?;
        let selected = Self::drawing_selection(editor)?;
        let object = doc.draw_order_owner(selected);
        match object.kind {
            ObjectKind::Mesh | ObjectKind::Slot => {}
            ObjectKind::Part
                if doc
                    .object_index()
                    .get(&ObjectRef::new(ObjectKind::DrawOrderGroup, &object.id))
                    .is_some() => {}
            _ => return None,
        }
        Some((editor.active_id()?, object))
    }

    pub(super) fn drawing_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        crate::panels::toolbar::PanelToolbar::new("draw-order-tools")
            .trailing_control(
                crate::panels::toolbar::focus_button(
                    "draw-order-current",
                    t!("editor.show_selected_object"),
                    self.drawing_target(cx).is_none(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some((document, object)) = this.drawing_target(cx) {
                        this.locate_object(document, object, cx);
                    }
                })),
            )
            .into_any_element()
    }

    pub(super) fn drawing_rows(
        &mut self,
        doc: &Document,
        model: &zipzi_core::state::DocumentState,
        frame: &std::sync::Arc<zipzi_core::DrawableFrame>,
        index: &std::sync::Arc<ObjectIndex>,
        document: DocumentId,
        selected: Option<&ObjectRef>,
        modeling: bool,
        disabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let draw_order = self.content.draw_order();
        if draw_order.document != Some(document) {
            *draw_order = DrawOrderPanel {
                document: Some(document),
                ..Default::default()
            };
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
                draw_order.collapsed.remove(id);
            }
            let mut next = if object.kind == ObjectKind::Slot {
                id.and_then(|id| index.draw_group(id))
            } else {
                index.draw_group(&object.id)
            };
            while let Some(group) = next {
                draw_order.collapsed.remove(&group.id);
                next = index.draw_group(&group.id);
            }
        }
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("ui.draw_order_rows");
        let projection = draw_order.rows(model, frame);
        if let Some((_, object)) = self.location.take()
            && let Some(row) = projection.iter().position(|row| row.object == object)
        {
            draw_order
                .scroll
                .scroll_to_item_strict(row, ScrollStrategy::Top);
        }
        let scroll = draw_order.scroll.clone();
        let owner = self.owner.clone();
        let model = model.clone();
        let index = index.clone();
        let list = uniform_list(
            "draw-order-rows",
            projection.len(),
            cx.processor(move |panel, range: std::ops::Range<usize>, _, cx| {
                #[cfg(feature = "bench-instrumentation")]
                let _span = zipzi_core::benchmark::span("ui.draw_order_visible_rows");
                let Some(owner) = owner.upgrade() else {
                    return Vec::new();
                };
                let state = owner.read(cx);
                let Some(doc) = state.editor.document() else {
                    return Vec::new();
                };
                let context = AuthoringContext::capture(&state.editor);
                let preview = doc.preview_revision();
                let states = modeling.then(|| doc.object_state_index());
                range
                    .map(|i| {
                        panel.drawing_row(
                            doc,
                            &model,
                            &index,
                            document,
                            selected.as_ref(),
                            modeling,
                            disabled,
                            context,
                            preview,
                            states.as_deref(),
                            &projection[i],
                            cx,
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&scroll);
        crate::ui::compact::scroll_frame(list, &scroll).into_any_element()
    }

    fn drawing_row(
        &self,
        doc: &Document,
        model: &zipzi_core::state::DocumentState,
        index: &ObjectIndex,
        document: DocumentId,
        selected: Option<&ObjectRef>,
        modeling: bool,
        disabled: bool,
        context: Option<AuthoringContext>,
        preview: u64,
        states: Option<&zipzi_editor_core::ObjectStateIndex>,
        row: &DrawingRow,
        cx: &Context<Self>,
    ) -> AnyElement {
        let DrawingRow {
            object,
            detail,
            child,
            group,
            member,
            value,
            depth,
            expanded,
        } = row;
        let (child, group, member, value, depth, expanded) =
            (*child, *group, *member, *value, *depth, *expanded);
        let object = object.clone();
        let detail = detail.text();
        let active = selected == Some(&object);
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
                && model.scene_binding_ids(&object.id).is_empty()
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
                        if !panel.content.draw_order().collapsed.remove(&id) {
                            panel.content.draw_order().collapsed.insert(id.clone());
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
            object: object.clone(),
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
        let row = row
            .when(modeling && !disabled, |el| {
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
                        if view.editor.editing_context()
                            != Some(zipzi_editor_core::EditingContext::Modeling)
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
                        .accessibility_label(format!("{} · {name}", t!("properties.draw_order")))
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
            });
        if modeling && child.is_some() {
            row.context_menu(clipboard_menu(self.owner.clone(), document, object))
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }
}

fn order_target(
    view: &EditorView,
    document: DocumentId,
    context: Option<AuthoringContext>,
    preview: u64,
) -> anyhow::Result<&Document> {
    anyhow::ensure!(
        view.editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling)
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
    if entity.read(cx).editor.editing_context() != Some(zipzi_editor_core::EditingContext::Modeling)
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

impl DrawOrderPanel {
    fn rows(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        frame: &std::sync::Arc<zipzi_core::DrawableFrame>,
    ) -> std::sync::Arc<[DrawingRow]> {
        use std::sync::Arc;
        let model_id = model.content_id();
        if let Some(cached) = &self.projection
            && Arc::ptr_eq(&cached.frame, frame)
            && cached.model == model_id
            && cached.collapsed == self.collapsed
        {
            return cached.rows.clone();
        }
        let Ok(layout) = EvaluationModel::prepared_evaluation(model) else {
            return Arc::from([]);
        };
        let rows = self.build_rows(model, frame, layout);
        self.projection = Some(DrawingProjection {
            frame: frame.clone(),
            model: model_id,
            collapsed: self.collapsed.clone(),
            rows: rows.clone(),
        });
        rows
    }

    fn build_rows(
        &self,
        model: &zipzi_core::state::DocumentState,
        frame: &zipzi_core::DrawableFrame,
        layout: &zipzi_core::evaluation::PreparedEvaluation,
    ) -> std::sync::Arc<[DrawingRow]> {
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
        while let Some((group, member, value, depth)) = pending.pop() {
            let (object, detail, child) = match member {
                DrawingMember::Mesh(i) => {
                    let Some(mesh) = frame.drawables.get(i) else {
                        continue;
                    };
                    (
                        ObjectRef::new(ObjectKind::Mesh, &mesh.id),
                        DrawingDetail::Mesh,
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

                    (
                        ObjectRef::new(ObjectKind::Slot, &slot.id),
                        DrawingDetail::Slot(name.map(str::to_owned)),
                        None,
                    )
                }
                DrawingMember::Group { part, group } => {
                    let id = layout.drawing_part_id(part);
                    let detail = DrawingDetail::Group {
                        offscreen: model.offscreen_for_part(id).is_some(),
                    };
                    (ObjectRef::new(ObjectKind::Part, id), detail, Some(group))
                }
            };
            let expanded = !self.collapsed.contains(&object.id);
            if let Some(group) = child.filter(|_| expanded) {
                extend(&mut pending, group, depth + 1);
            }
            rows.push(DrawingRow {
                object,
                detail,
                child,
                group,
                member,
                value,
                depth,
                expanded,
            });
        }
        rows.into()
    }
}
