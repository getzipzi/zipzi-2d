//! Independent Dock identities backed by the same document projection and context.
use crate::authoring::AuthoringContext;
use crate::{EditorView, t, ui::compact};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{
    ActiveTheme, WindowExt,
    dock::{BasePanel, Panel, PanelEvent},
};
use gpui_kit::{prelude::*, *};
use std::{cell::Cell, rc::Rc, sync::Arc};
use zipzi_editor_core::{
    DocumentId, EditorCommand, ObjectIndex, ObjectKind, ObjectRef, PanelKind, RelationKind,
};

mod binding;
mod drawing;
mod relations;
mod skeletal;
mod texture;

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

pub struct DocumentPanel {
    owner: WeakEntity<EditorView>,
    pub kind: PanelKind,
    focus: FocusHandle,
    _observe: Subscription,
    _activation: Subscription,
    indirect: bool,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    dragging: Option<(DocumentId, ObjectRef, AuthoringContext)>,
    bounds_binding: Option<(DocumentId, ObjectRef)>,
    collapsed_draw_groups: std::collections::HashSet<String>,
    drawing_document: Option<DocumentId>,
    expanded_skins: std::collections::HashSet<String>,
    skin_document: Option<DocumentId>,
    row_sequence: usize,
    location: Option<(DocumentId, ObjectRef)>,
    scroll: ScrollHandle,
    #[cfg(test)]
    pointer_move_updates: usize,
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
                    this.dragging = None;
                }
            }),
            owner,
            kind,
            indirect: false,
            bounds: Rc::default(),
            dragging: None,
            bounds_binding: None,
            collapsed_draw_groups: Default::default(),
            drawing_document: None,
            expanded_skins: Default::default(),
            skin_document: None,
            row_sequence: 0,
            location: None,
            scroll: ScrollHandle::new(),
            #[cfg(test)]
            pointer_move_updates: 0,
        })
    }
    #[cfg(test)]
    pub(crate) fn pointer_move_updates(&self) -> usize {
        self.pointer_move_updates
    }
    pub fn cancel_drag(&mut self) {
        self.dragging = None;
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
                    EditorCommand::Navigate(_) | EditorCommand::OpenBinding(_)
                ) && !owner.prepare_property_inputs(document, window, cx)
                {
                    return;
                }
                if let EditorCommand::Navigate(object) = &command {
                    let result =
                        owner.inspect_authoring_object(document, object.clone(), false, window, cx);
                    let clicked_constraint = self.kind == PanelKind::Constraints
                        && object.kind == ObjectKind::RigConstraint;
                    if result.is_ok() && !clicked_constraint {
                        let skin_content =
                            self.kind == PanelKind::Skins && object.kind != ObjectKind::Skin;
                        if skin_content && let Some(dock) = &owner.dock {
                            dock.show(PanelKind::BoneTree, None, window, cx);
                        }
                        owner.defer_authoring_location(
                            document,
                            object.clone(),
                            skin_content.then_some(zipzi_editor_core::PaletteProjection::Skeleton),
                            false,
                            true,
                            window,
                            cx,
                        );
                    }
                    owner.complete_edit(result, cx);
                    return;
                }
                let opens_binding = matches!(&command, EditorCommand::OpenBinding(_));
                let result = owner.editor.execute_for(document, command);
                if opens_binding && result.is_ok() {
                    owner.reveal_keyforms(window, cx);
                }
                owner.complete_edit(result, cx);
            });
        }
    }
    fn track_object_row(&mut self, document: DocumentId, object: &ObjectRef) {
        self.row_sequence += 1;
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
        div()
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.run(document, EditorCommand::Navigate(r.clone()), window, cx)
            }))
            .into_any_element()
    }
    fn keyforms(
        &mut self,
        index: Arc<ObjectIndex>,
        context: zipzi_editor_core::PanelContext,
        parameters: Vec<zipzi_editor_core::ParameterValue>,
        document: DocumentId,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div().size_full().min_h_0().flex().flex_col().gap_1().p_1();
        let captured = self
            .owner
            .upgrade()
            .and_then(|v| AuthoringContext::capture(&v.read(cx).editor));
        let Some(binding) = context
            .active_binding
            .as_ref()
            .and_then(|r| index.binding(r))
        else {
            body = body.child(t!("editor.choose_binding"));
            if let Some(target) = context.selection.as_ref().filter(|o| {
                matches!(
                    o.kind,
                    ObjectKind::Mesh | ObjectKind::Deformer | ObjectKind::Part | ObjectKind::Bone
                )
            }) {
                body = body.child(
                    self.binding_manage(
                        target,
                        if index
                            .bindings
                            .iter()
                            .any(|b| !b.blend && &b.target == target)
                        {
                            crate::authoring::binding::Control::Open
                        } else {
                            crate::authoring::binding::Control::Create
                        },
                        cx,
                    ),
                );
            }
            for b in &index.bindings {
                if context.selection.as_ref() == Some(&b.target) {
                    body =
                        body.child(self.row(&index, &b.reference, b.layout(), document, false, cx));
                }
            }
            return body.into_any_element();
        };
        let b = binding;
        if !b.blend
            && matches!(
                b.reference.kind,
                ObjectKind::MeshBinding | ObjectKind::SceneBinding
            )
        {
            body = body.child(self.binding_manage(
                &b.reference,
                crate::authoring::binding::Control::Open,
                cx,
            ));
        }
        body = body
            .child(format!(
                "{} · {}",
                index.name(&b.target),
                if b.blend { "BlendShape" } else { "Keyform" }
            ))
            .child(b.layout())
            .child(
                b.axes
                    .iter()
                    .map(|a| {
                        format!(
                            "{}: {:?}",
                            index.name(&ObjectRef::new(ObjectKind::Parameter, &a.parameter_id)),
                            a.keys
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" × "),
            );
        if !b.supports_parameter_pad()
            || b.axes.iter().filter(|a| !a.parameter_id.is_empty()).count() > 2
        {
            return body
                .child(t!("editor.binding_pad_unavailable"))
                .child(self.keyform_list(index.clone(), &b.reference, document, disabled, cx))
                .into_any_element();
        }
        let binding_axes: Vec<_> = b
            .axes
            .iter()
            .filter(|a| !a.parameter_id.is_empty())
            .collect();
        if binding_axes.is_empty() {
            return body.child(t!("editor.no_items")).into_any_element();
        }
        let axes: Vec<_> = binding_axes
            .iter()
            .filter_map(|a| parameters.iter().find(|p| p.id == a.parameter_id).cloned())
            .collect();
        if axes.len() != binding_axes.len() {
            return body
                .child(t!("editor.missing_reference"))
                .into_any_element();
        }
        let coordinate: Vec<_> = axes.iter().map(|p| p.value).collect();
        let stored = b.points.iter().any(|p| p == &coordinate);
        body = body.child(format!(
            "{}: {:?} · {}",
            t!("editor.preview_coordinates"),
            coordinate,
            if stored {
                t!("editor.stored_keyform")
            } else {
                t!("editor.interpolated_preview")
            }
        ));
        let fraction = |v: f32, p: &zipzi_editor_core::ParameterValue| {
            if p.maximum > p.minimum {
                ((v - p.minimum) / (p.maximum - p.minimum)).clamp(0., 1.)
            } else {
                0.
            }
        };
        let mut grid = Vec::new();
        let theme = cx.theme().clone();
        for key in &binding_axes[0].keys {
            grid.push(
                div()
                    .absolute()
                    .left(relative(fraction(*key, &axes[0])))
                    .top_0()
                    .w(px(1.))
                    .h_full()
                    .bg(theme.border)
                    .into_any_element(),
            );
        }
        if axes.len() == 2 {
            for key in &binding_axes[1].keys {
                grid.push(
                    div()
                        .absolute()
                        .top(relative(1. - fraction(*key, &axes[1])))
                        .left_0()
                        .h(px(1.))
                        .w_full()
                        .bg(theme.border)
                        .into_any_element(),
                );
            }
        }
        for (i, point) in b.points.iter().enumerate() {
            let x = fraction(point[0], &axes[0]);
            let y = if axes.len() == 2 {
                1. - fraction(point[1], &axes[1])
            } else {
                0.5
            };
            let active = &coordinate == point;
            let reference = b.reference.clone();
            grid.push(
                div()
                    .id(SharedString::from(format!("keyform-{i}")))
                    .test_support()
                    .absolute()
                    .left(relative(x))
                    .top(relative(y))
                    .ml(-px(5.))
                    .mt(-px(5.))
                    .size(px(10.))
                    .rounded_full()
                    .border_1()
                    .border_color(theme.green)
                    .bg(if active { theme.green } else { theme.muted })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if !disabled
                                && this.owner.upgrade().is_some_and(|v| {
                                    AuthoringContext::capture(&v.read(cx).editor) == captured
                                })
                            {
                                this.run(
                                    document,
                                    EditorCommand::PreviewKeyform {
                                        binding: reference.clone(),
                                        point: i,
                                    },
                                    window,
                                    cx,
                                );
                            }
                        }),
                    )
                    .into_any_element(),
            );
        }
        let x = fraction(axes[0].value, &axes[0]);
        let y = if axes.len() == 2 {
            1. - fraction(axes[1].value, &axes[1])
        } else {
            0.5
        };
        let reference = b.reference.clone();
        let binding = (document, reference.clone());
        if self.bounds_binding.as_ref() != Some(&binding) {
            self.bounds_binding = Some(binding);
            self.bounds = Rc::default();
        }
        let bounds = self.bounds.clone();
        let pad = div()
            .id("binding-keyform-pad")
            .test_support()
            .relative()
            .mx_2()
            .my_1()
            .flex_1()
            .min_h(px(38.))
            .bg(theme.muted)
            .border_1()
            .border_color(theme.border)
            .on_prepaint(move |rect, _, _| bounds.set(rect))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if disabled
                        || this.owner.upgrade().is_none_or(|v| {
                            AuthoringContext::capture(&v.read(cx).editor) != captured
                        })
                    {
                        return;
                    }
                    let Some(context) = captured else {
                        return;
                    };
                    this.dragging = Some((document, reference.clone(), context));
                    this.move_preview(event.position, window, cx);
                }),
            )
            .children(grid)
            .child(
                div()
                    .id("keyform-preview-coordinate")
                    .test_support()
                    .absolute()
                    .left(relative(x))
                    .top(relative(y))
                    .ml(-px(7.))
                    .mt(-px(7.))
                    .size(px(14.))
                    .rounded_full()
                    .border_2()
                    .border_color(if stored { theme.green } else { theme.red }),
            );
        body = body.child(pad);
        body.into_any_element()
    }
    fn move_preview(&mut self, point: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((document, reference, captured)) = self.dragging.clone() else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = owner.read(cx);
        let Some(doc) = state.editor.document() else {
            return;
        };
        let bounds = self.bounds.get();
        if self.bounds_binding.as_ref() != Some(&(document, reference.clone()))
            || AuthoringContext::capture(&state.editor) != Some(captured)
            || state.editor.active_id() != Some(document)
            || doc.context().active_binding.as_ref() != Some(&reference)
            || bounds.size.width <= px(0.)
            || bounds.size.height <= px(0.)
        {
            self.dragging = None;
            return;
        }
        let index = doc.object_index();
        let Some(b) = index.binding(&reference) else {
            return;
        };
        let parameters = doc.parameters();
        let mut values = Vec::new();
        for (i, a) in b
            .axes
            .iter()
            .filter(|a| !a.parameter_id.is_empty())
            .enumerate()
            .take(2)
        {
            let Some(p) = parameters.iter().find(|p| p.id == a.parameter_id) else {
                return;
            };
            let f = if i == 0 {
                (point.x - bounds.left()).as_f32() / bounds.size.width.as_f32()
            } else {
                (bounds.bottom() - point.y).as_f32() / bounds.size.height.as_f32()
            };
            values.push((
                a.parameter_id.clone(),
                p.minimum + (p.maximum - p.minimum) * f.clamp(0., 1.),
            ));
        }
        self.run(
            document,
            EditorCommand::SetPreviewParameters { values },
            window,
            cx,
        );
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
        let disabled = state.modal || state.editor.is_busy();
        let mut body = div()
            .id(SharedString::from(format!("{}-body", self.kind.name())))
            .test_support()
            .h_full()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .w_full();
        if matches!(self.kind, PanelKind::Skins | PanelKind::Constraints) {
            body = body.children(
                self.skeletal_rows(
                    &doc.skeletal_document(),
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
            let modeling = state.editor.workspace() == zipzi_editor_core::WorkspaceKind::Modeling;
            let pose = if modeling {
                state
                    .editor
                    .evaluated_frame()
                    .map(|frame| (doc.skeletal_document(), frame))
            } else {
                state.animation_frame().map(|frame| {
                    (
                        frame.state.drawing_model.clone(),
                        frame.state.drawable_frame.clone(),
                    )
                })
            };
            if let Some((model, frame)) = pose {
                body = body.children(self.drawing_rows(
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
                    context.inspected.as_ref() == Some(&r),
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
                            if phase == DispatchPhase::Capture && moving.read(cx).dragging.is_some()
                            {
                                moving.update(cx, |p, cx| {
                                    #[cfg(test)]
                                    {
                                        p.pointer_move_updates += 1;
                                    }
                                    if event.pressed_button == Some(MouseButton::Left) {
                                        p.move_preview(event.position, window, cx);
                                    } else {
                                        p.dragging = None;
                                    }
                                });
                            }
                        });
                        let releasing = panel.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, _, _, cx| {
                            if event.button == MouseButton::Left
                                && releasing.read(cx).dragging.is_some()
                            {
                                releasing.update(cx, |p, _| p.dragging = None);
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
