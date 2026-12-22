//! Independent Dock identities backed by the same document projection and context.
use crate::authoring::AuthoringContext;
use crate::{EditorView, t, ui::compact};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::component::{
    ActiveTheme, WindowExt,
    dock::{BasePanel, Panel, PanelEvent},
};
use gpui_kit::{prelude::*, *};
use zipzi_editor_core::{
    DocumentId, EditorCommand, ObjectIndex, ObjectKind, ObjectRef, PanelKind, RelationKind,
};

mod binding;
mod drawing;
mod keyforms;
mod relations;
mod skeletal;
mod texture;

use keyforms::KeyformsPanel;
use relations::RelationsPanel;
use skeletal::SkeletalListPanel;

fn includes(panel: PanelKind, kind: ObjectKind) -> bool {
    use ObjectKind as K;
    match panel {
        PanelKind::BlendShapes => matches!(
            kind,
            K::BlendBinding | K::BlendKeyTable | K::BlendConstraint
        ),
        PanelKind::DrawOrder => matches!(kind, K::Slot | K::Mesh | K::Part | K::DrawOrderGroup),
        PanelKind::Glue => kind == K::Glue,
        PanelKind::Skins => kind == K::Skin,
        PanelKind::Constraints => kind == K::RigConstraint,
        PanelKind::Pose => matches!(kind, K::Pose | K::PoseGroup | K::PoseEntry | K::PoseLink),
        PanelKind::Resources => matches!(kind, K::Texture | K::Attachment),
        _ => false,
    }
}

enum DocumentPanelContent {
    Keyforms(KeyformsPanel),
    DrawOrder(drawing::DrawOrderPanel),
    Relations(RelationsPanel),
    Skeletal(SkeletalListPanel),
    Objects,
}

impl DocumentPanelContent {
    fn new(kind: PanelKind, window: &mut Window, cx: &mut Context<DocumentPanel>) -> Self {
        match kind {
            PanelKind::Keyforms => Self::Keyforms(Default::default()),
            PanelKind::DrawOrder => Self::DrawOrder(Default::default()),
            PanelKind::Relations => Self::Relations(RelationsPanel::new(window, cx)),
            PanelKind::Skins | PanelKind::Constraints => Self::Skeletal(Default::default()),
            _ => Self::Objects,
        }
    }

    fn keyforms(&self) -> Option<&KeyformsPanel> {
        if let Self::Keyforms(panel) = self {
            Some(panel)
        } else {
            None
        }
    }

    fn keyforms_mut(&mut self) -> Option<&mut KeyformsPanel> {
        if let Self::Keyforms(panel) = self {
            Some(panel)
        } else {
            None
        }
    }

    fn draw_order(&mut self) -> &mut drawing::DrawOrderPanel {
        let Self::DrawOrder(panel) = self else {
            unreachable!("Draw Order panel required")
        };
        panel
    }

    fn relations(&mut self) -> &mut RelationsPanel {
        let Self::Relations(panel) = self else {
            unreachable!("Relations panel required")
        };
        panel
    }

    fn skeletal(&self) -> &SkeletalListPanel {
        let Self::Skeletal(panel) = self else {
            unreachable!("Skeletal panel required")
        };
        panel
    }

    fn skeletal_mut(&mut self) -> &mut SkeletalListPanel {
        let Self::Skeletal(panel) = self else {
            unreachable!("Skeletal panel required")
        };
        panel
    }
}

pub struct DocumentPanel {
    owner: WeakEntity<EditorView>,
    pub kind: PanelKind,
    focus: FocusHandle,
    _observe: Subscription,
    _activation: Subscription,
    content: DocumentPanelContent,
    row_sequence: usize,
    selectable_rows: Vec<ObjectRef>,
    location: Option<(DocumentId, ObjectRef)>,
    scroll: ScrollHandle,
}
impl DocumentPanel {
    pub fn new(
        owner: WeakEntity<EditorView>,
        kind: PanelKind,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| Self {
            focus: cx.focus_handle(),
            _observe: crate::invalidation::EditorInvalidation::observe(&owner, kind, cx),
            _activation: cx.observe_window_activation(window, |this: &mut Self, window, _| {
                if !window.is_window_active() {
                    this.cancel_drag();
                }
            }),
            owner,
            kind,
            content: DocumentPanelContent::new(kind, window, cx),
            row_sequence: 0,
            selectable_rows: vec![],
            location: None,
            scroll: ScrollHandle::new(),
        })
    }
    #[cfg(test)]
    pub(crate) fn pointer_move_updates(&self) -> usize {
        self.content
            .keyforms()
            .map_or(0, |p| p.pointer_move_updates)
    }
    pub fn cancel_drag(&mut self) {
        if let Some(state) = self.content.keyforms_mut() {
            state.dragging = None;
        }
    }

    fn dragging_keyforms(&self) -> bool {
        self.content
            .keyforms()
            .is_some_and(|state| state.dragging.is_some())
    }
    pub(crate) fn locate_object(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
        cx: &mut Context<Self>,
    ) {
        self.location = Some((document, object));
        cx.notify();
    }
    fn run(&self, document: DocumentId, command: EditorCommand, window: &mut Window, cx: &mut App) {
        if window.has_active_dialog(cx) {
            return;
        }
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |owner, cx| {
                if owner.modal
                    || owner.editor.is_busy()
                    || owner.editor.active_id() != Some(document)
                {
                    return;
                }
                if matches!(
                    &command,
                    EditorCommand::Navigate(_)
                        | EditorCommand::OpenBinding(_)
                        | EditorCommand::SelectObjects(_)
                ) && !owner.prepare_property_inputs(document, window, cx)
                {
                    return;
                }
                if let EditorCommand::Navigate(object) = &command {
                    let result = if self.kind == PanelKind::Skins && object.kind != ObjectKind::Skin
                    {
                        owner.show_object(
                            document,
                            object.clone(),
                            Some(zipzi_editor_core::PaletteProjection::Skeleton),
                            window,
                            cx,
                        )
                    } else {
                        owner.inspect_panel_object(document, object, self.kind, window, cx)
                    };
                    owner.complete_edit(result, cx);
                    return;
                }
                let opens_binding = matches!(&command, EditorCommand::OpenBinding(_));
                let result = owner.editor.execute_for(document, command);
                if opens_binding && result.is_ok() {
                    owner.show_panel(PanelKind::Keyforms, window, cx);
                }
                owner.complete_edit(result, cx);
            });
        }
    }
    fn select_panel_row(
        &self,
        document: DocumentId,
        row: &ObjectRef,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let editor = &owner.read(cx).editor;
        if editor.editing_context() != Some(zipzi_editor_core::EditingContext::Modeling)
            || !self.selectable_rows.contains(row)
        {
            return self.run(document, EditorCommand::Navigate(row.clone()), window, cx);
        }
        if !(modifiers.shift || crate::settings::primary_modifier(modifiers)) {
            // Navigating a resource normally leaves the canvas selection alone.
            // A plain click after a resource range must collapse that range.
            if self.kind == PanelKind::Resources
                && editor
                    .workspace_selection()
                    .iter()
                    .any(|o| includes(self.kind, o.kind))
            {
                return self.run(
                    document,
                    EditorCommand::SelectObjects(vec![row.clone()]),
                    window,
                    cx,
                );
            }
            return self.run(document, EditorCommand::Navigate(row.clone()), window, cx);
        }
        let target = zipzi_editor_core::CommandTarget::Document(document);
        let mut selected = editor.object_clipboard_selection(target).into_owned();
        selected.retain(|o| includes(self.kind, o.kind));
        let objects = crate::authoring::object_clipboard::extend_selection(
            selected,
            row,
            modifiers,
            &self.selectable_rows,
            None,
        );
        self.run(document, EditorCommand::SelectObjects(objects), window, cx);
    }

    fn track_object_row(&mut self, document: DocumentId, object: &ObjectRef) {
        self.row_sequence += 1;
        if matches!(
            self.kind,
            PanelKind::Resources | PanelKind::Glue | PanelKind::Skins | PanelKind::BlendShapes
        ) {
            self.selectable_rows.push(object.clone());
        }
        if self
            .location
            .as_ref()
            .is_some_and(|(id, r)| *id == document && r == object)
        {
            self.scroll.scroll_to_top_of_item(
                self.row_sequence - 1 + usize::from(self.kind == PanelKind::DrawOrder),
            );
            self.location = None;
        }
    }
    fn row(
        &mut self,
        index: &ObjectIndex,
        r: &ObjectRef,
        detail: String,
        document: DocumentId,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = r.clone();
        let owner = self.owner.clone();
        let r = r.clone();
        self.track_object_row(document, &r);
        let sequence = self.row_sequence;
        let theme = cx.theme();
        let info = index.get(&r);
        let name = index.name(&r).to_owned();
        let diagnostic = info.and_then(|i| i.diagnostic.as_ref()).cloned();
        let state = if info.is_some_and(|i| i.enabled == Some(false)) {
            t!("editor.object_disabled").into_owned()
        } else {
            String::new()
        };
        let id = format!(
            "{}-{:?}-{}-{sequence}-{detail}",
            self.kind.name(),
            r.kind,
            r.id
        );
        let element = div()
            .id(SharedString::from(id))
            .test_support()
            .rounded_none()
            .w_full()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .bg(if selected {
                theme.primary.opacity(0.15)
            } else {
                gpui::transparent_black()
            })
            .hover(|s| {
                s.bg(if selected {
                    theme.primary.opacity(0.22)
                } else {
                    theme.muted
                })
            })
            .cursor_pointer()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(format!("{name} · {:?}", r.kind)),
            )
            .when(!detail.is_empty(), |s| {
                s.child(div().text_color(theme.muted_foreground).child(detail))
            })
            .when(!state.is_empty(), |s| {
                s.child(div().text_color(theme.muted_foreground).child(state))
            })
            .when_some(diagnostic, |s, d| {
                s.child(div().text_color(theme.yellow).child(d))
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.select_panel_row(document, &r, event.modifiers(), window, cx)
            }));
        if matches!(
            self.kind,
            PanelKind::Glue | PanelKind::Resources | PanelKind::BlendShapes
        ) {
            element
                .context_menu(clipboard_menu(owner, document, row))
                .into_any_element()
        } else {
            element.into_any_element()
        }
    }
}

fn clipboard_menu(
    owner: WeakEntity<EditorView>,
    document: DocumentId,
    row: ObjectRef,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu {
    move |menu, window, cx| {
        let Some(entity) = owner.upgrade() else {
            return menu;
        };
        if window.has_active_dialog(cx) || entity.read(cx).editor.active_id() != Some(document) {
            return menu;
        }
        crate::authoring::object_clipboard::append_menu(
            compact::menu(menu),
            &entity,
            document,
            &row,
            cx,
        )
    }
}

impl EventEmitter<PanelEvent> for DocumentPanel {}
impl Focusable for DocumentPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl BasePanel for DocumentPanel {
    fn panel_name(&self) -> &'static str {
        self.kind.name()
    }
    fn zoomable(&self, _: &App) -> bool {
        false
    }
}
impl Panel for DocumentPanel {
    fn inner_padding(&self, _: &App) -> bool {
        !matches!(
            self.kind,
            PanelKind::Relations | PanelKind::Skins | PanelKind::Constraints
        )
    }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        SharedString::from(t!(self.kind.label()).into_owned())
    }
}
impl crate::docking::header::PanelHeader for DocumentPanel {
    fn render_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.kind {
            PanelKind::Skins => self.skins_toolbar(window, cx),
            PanelKind::Constraints => self.constraints_toolbar(window, cx),
            PanelKind::Resources => self.texture_toolbar(window, cx),
            _ => Empty.into_any_element(),
        }
    }
}
impl Render for DocumentPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = crate::benchmark::parameter_overlay::ui_span(match self.kind {
            PanelKind::Keyforms => "ui.keyforms_render",
            PanelKind::DrawOrder => "ui.draw_order_render",
            _ => "ui.document_panel_render",
        });
        self.row_sequence = 0;
        self.selectable_rows.clear();
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let dialog = window.has_active_dialog(cx);
        let state = owner.read(cx);
        let Some(doc) = state.editor.document() else {
            return div()
                .p_3()
                .child(t!("editor.no_document"))
                .into_any_element();
        };
        let Some(document) = state.editor.active_id() else {
            return div().into_any_element();
        };
        if self.kind == PanelKind::Relations {
            return self.relations(doc, document, cx);
        }
        let index = doc.object_index();
        if let Some((id, object)) = &mut self.location {
            if *id != document {
                self.location = None;
            } else {
                let mut seen = std::collections::HashSet::new();
                while !includes(self.kind, object.kind) && seen.insert(object.clone()) {
                    let Some(parent) = index
                        .incoming(object)
                        .find(|r| r.kind == RelationKind::Contains)
                        .map(|r| r.source.clone())
                    else {
                        break;
                    };
                    *object = parent;
                }
            }
        }
        let context = doc.context().clone();
        let modeling =
            state.editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling);
        let disabled = state.modal || state.editor.is_busy();
        let mut body = div()
            .id(SharedString::from(format!("{}-body", self.kind.name())))
            .test_support()
            .h_full()
            .min_h_0()
            .when(self.kind != PanelKind::DrawOrder, |body| {
                body.overflow_y_scroll().track_scroll(&self.scroll)
            })
            .flex()
            .flex_col()
            .w_full();
        if matches!(self.kind, PanelKind::Skins | PanelKind::Constraints) {
            body = body.children(
                self.skeletal_rows(
                    &doc.skeletal_document(),
                    if modeling { &context.selections } else { &[] },
                    &index,
                    document,
                    state
                        .editor
                        .active_inspection()
                        .and_then(|inspection| inspection.object())
                        .as_ref(),
                    disabled || dialog,
                    cx,
                ),
            );
        } else if self.kind == PanelKind::Keyforms {
            body = body.h_full().child(self.keyforms(
                index,
                context,
                doc.parameters(),
                document,
                disabled,
                cx,
            ));
        } else if self.kind == PanelKind::DrawOrder {
            body = body.child(div().p_2().child(t!("editor.draw_order_direction")));
            let pose = if modeling {
                state
                    .editor
                    .evaluated_frame()
                    .map(|frame| (doc.skeletal_document(), frame))
            } else {
                state.animation_frame().and_then(|frame| {
                    Some((
                        frame.state.drawing_model.clone(),
                        frame.state.drawable_frame.clone()?,
                    ))
                })
            };
            if let Some((model, frame)) = pose {
                body = body.child(self.drawing_rows(
                    doc,
                    &model,
                    &frame,
                    &index,
                    document,
                    if modeling {
                        context.selection.as_ref()
                    } else {
                        state.editor.workspace_selection().first()
                    },
                    modeling,
                    disabled || dialog,
                    cx,
                ));
            } else if !modeling {
                body = body.child(div().p_2().child(t!("workspace.no_presented_values")));
            }
        } else {
            if self.kind == PanelKind::Resources {
                body = body.child(self.texture_imports(cx));
            }
            let references: Vec<_> = index
                .objects
                .iter()
                .filter(|x| includes(self.kind, x.reference.kind))
                .map(|x| x.reference.clone())
                .collect();
            let allowed: std::collections::HashSet<_> = references.iter().cloned().collect();
            fn visit(
                r: &ObjectRef,
                index: &ObjectIndex,
                allowed: &std::collections::HashSet<ObjectRef>,
                path: &mut Vec<ObjectRef>,
                out: &mut Vec<(ObjectRef, usize)>,
            ) {
                if path.contains(r) {
                    return;
                }
                out.push((r.clone(), path.len()));
                path.push(r.clone());
                for e in index
                    .outgoing(r)
                    .filter(|e| e.kind == RelationKind::Contains && allowed.contains(&e.target))
                {
                    visit(&e.target, index, allowed, path, out);
                }
                path.pop();
            }
            let mut rows = Vec::new();
            for r in &references {
                if !index
                    .incoming(r)
                    .any(|e| e.kind == RelationKind::Contains && allowed.contains(&e.source))
                {
                    visit(r, &index, &allowed, &mut Vec::new(), &mut rows);
                }
            }
            for r in &references {
                if !rows.iter().any(|(row, _)| row == r) {
                    visit(r, &index, &allowed, &mut Vec::new(), &mut rows);
                }
            }
            for (r, depth) in rows {
                let uses = index
                    .incoming(&r)
                    .filter(|e| e.kind != RelationKind::Contains)
                    .count();
                let detail = if matches!(
                    r.kind,
                    ObjectKind::Texture
                        | ObjectKind::Attachment
                        | ObjectKind::BlendKeyTable
                        | ObjectKind::BlendConstraint
                ) {
                    if uses == 0 {
                        t!("editor.unused_object").into_owned()
                    } else {
                        format!("{}: {}", t!("editor.used_by"), uses)
                    }
                } else {
                    index
                        .outgoing(&r)
                        .filter(|e| e.kind != RelationKind::Contains)
                        .map(|e| {
                            format!(
                                "{} {} {}",
                                e.kind.label(false),
                                index.name(&e.target),
                                e.detail
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(" · ")
                };
                let row = self.row(
                    &index,
                    &r,
                    detail,
                    document,
                    context.inspected.as_ref() == Some(&r)
                        || (modeling && context.selections.contains(&r)),
                    cx,
                );
                body = body.child(div().flex_shrink_0().pl(px(depth as f32 * 12.)).child(row));
            }
            if references.is_empty() {
                body = body.child(div().p_3().child(t!("editor.no_items")));
            }
        }
        let panel = cx.entity();
        div()
            .id(SharedString::from(format!("{}-panel", self.kind.name())))
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_xs()
            .track_focus(&self.focus)
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let moving = panel.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture
                                && moving.read(cx).dragging_keyforms()
                            {
                                moving.update(cx, |p, cx| {
                                    #[cfg(test)]
                                    {
                                        p.content
                                            .keyforms_mut()
                                            .expect("Keyforms panel required")
                                            .pointer_move_updates += 1;
                                    }
                                    if event.pressed_button == Some(MouseButton::Left) {
                                        p.move_preview(event.position, window, cx);
                                    } else {
                                        p.cancel_drag();
                                    }
                                });
                            }
                        });
                        let releasing = panel.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, _, _, cx| {
                            if event.button == MouseButton::Left
                                && releasing.read(cx).dragging_keyforms()
                            {
                                releasing.update(cx, |p, _| p.cancel_drag());
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(compact::scroll_frame(body, &self.scroll))
            .into_any_element()
    }
}

/// Readable scalar/nested configuration rows for the shared property inspector.
pub fn property_rows(value: &serde_json::Value) -> Vec<(String, String)> {
    fn scalar_text(value: &serde_json::Value) -> Option<String> {
        match value {
            serde_json::Value::String(text) => Some(text.clone()),
            serde_json::Value::Number(num) => Some(num.to_string()),
            serde_json::Value::Bool(flag) => Some(flag.to_string()),
            _ => None,
        }
    }

    fn compact_object_summary(value: &serde_json::Value) -> Option<String> {
        let serde_json::Value::Object(fields) = value else {
            return None;
        };
        let has_identity = fields.keys().any(|key| {
            matches!(
                key.as_str(),
                "id" | "name" | "runtime_id" | "parameter_id" | "clip_id"
            )
        });
        if has_identity {
            return None;
        }
        let mut parts = Vec::new();
        let mut entries: Vec<_> = fields.iter().collect();
        entries.sort_by_key(|(name, _)| *name);
        for (name, field) in entries {
            match field {
                serde_json::Value::Null => continue,
                serde_json::Value::Object(nested) if nested.is_empty() => continue,
                serde_json::Value::Object(nested)
                    if nested.len() <= 2 && nested.values().all(|v| scalar_text(v).is_some()) =>
                {
                    let mut coords: Vec<_> = nested.iter().collect();
                    coords.sort_by_key(|(k, _)| *k);
                    let tuple = coords
                        .into_iter()
                        .filter_map(|(_, v)| scalar_text(v))
                        .collect::<Vec<_>>()
                        .join(", ");
                    parts.push(format!("{name}: ({tuple})"));
                }
                _ => {
                    let text = scalar_text(field)?;
                    parts.push(format!("{name}: {text}"));
                }
            }
        }
        (!parts.is_empty() && parts.len() <= 5).then(|| parts.join(", "))
    }

    fn walk(value: &serde_json::Value, path: String, rows: &mut Vec<(String, String)>) {
        match value {
            serde_json::Value::Null => {}
            serde_json::Value::Object(fields) => {
                if fields.is_empty() {
                    return;
                }
                // Unwrap single-variant Rust enum wrappers (e.g. `{"Resolved": {...}}`).
                if fields.len() == 1 {
                    let (variant, inner) = fields.iter().next().unwrap();
                    if variant
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_ascii_uppercase())
                        && inner.is_object()
                    {
                        walk(inner, path, rows);
                        return;
                    }
                }
                let mut entries: Vec<_> = fields.iter().collect();
                entries.sort_by_key(|(name, _)| (name.as_str() != "name", name.as_str()));
                for (name, value) in entries {
                    walk(
                        value,
                        if path.is_empty() {
                            name.clone()
                        } else {
                            format!("{path}.{name}")
                        },
                        rows,
                    );
                }
            }
            serde_json::Value::Array(items) => {
                if items.is_empty() {
                    rows.push((path, "[]".into()));
                } else if items.iter().all(|item| scalar_text(item).is_some()) {
                    rows.push((
                        path,
                        serde_json::to_string(items).unwrap_or_else(|_| "[]".into()),
                    ));
                } else {
                    for (i, item) in items.iter().enumerate() {
                        let item_path = format!("{path}[{i}]");
                        if let Some(summary) = compact_object_summary(item) {
                            rows.push((item_path, summary));
                        } else {
                            walk(item, item_path, rows);
                        }
                    }
                }
            }
            serde_json::Value::String(text) => rows.push((path, text.clone())),
            _ => rows.push((path, value.to_string())),
        }
    }
    let mut rows = Vec::new();
    walk(value, String::new(), &mut rows);
    rows
}
