use super::*;
use std::{cell::Cell, rc::Rc, sync::Arc};

#[derive(Default)]
pub(super) struct KeyformsPanel {
    pub(super) bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) dragging: Option<(DocumentId, ObjectRef, AuthoringContext)>,
    pub(super) bounds_binding: Option<(DocumentId, ObjectRef)>,
    #[cfg(test)]
    pub(super) pointer_move_updates: usize,
}

impl DocumentPanel {
    pub(super) fn keyforms(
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
        let state = self
            .content
            .keyforms_mut()
            .expect("Keyforms panel required");
        if state.bounds_binding.as_ref() != Some(&binding) {
            state.bounds_binding = Some(binding);
            state.bounds = Rc::default();
        }
        let bounds = state.bounds.clone();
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
                    this.content
                        .keyforms_mut()
                        .expect("Keyforms panel required")
                        .dragging = Some((document, reference.clone(), context));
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
    pub(super) fn move_preview(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((document, reference, captured)) =
            self.content.keyforms().and_then(|p| p.dragging.clone())
        else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = owner.read(cx);
        let Some(doc) = state.editor.document() else {
            return;
        };
        let keyforms = self.content.keyforms().expect("Keyforms panel required");
        let bounds = keyforms.bounds.get();
        if keyforms.bounds_binding.as_ref() != Some(&(document, reference.clone()))
            || AuthoringContext::capture(&state.editor) != Some(captured)
            || state.editor.active_id() != Some(document)
            || doc.context().active_binding.as_ref() != Some(&reference)
            || bounds.size.width <= px(0.)
            || bounds.size.height <= px(0.)
        {
            self.cancel_drag();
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
