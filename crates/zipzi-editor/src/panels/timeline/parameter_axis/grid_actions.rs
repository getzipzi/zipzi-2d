//! Grid controls use the same document snapshot and address as the other
//! properties in the group. Validate the live source again after settling inputs.
use super::*;
use crate::panels::timeline::calls::{Address, Field, confirm};
use zipzi_core::{function::FunctionEdit, state::DocumentState};
use zipzi_editor_core::{
    EditPreview, FunctionTarget, GridRow, GridScalar, ParameterTimelineSource,
};

impl EditorView {
    pub(super) fn plan_grid_edit(
        &mut self,
        document: DocumentId,
        source: ParameterTimelineSource,
        edit: FunctionEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<EditPreview<FunctionTarget>> {
        if self.editor.active_id() != Some(document)
            || !self.prepare_property_inputs(document, window, cx)
        {
            return None;
        }
        let doc = self.editor.document()?;
        if doc.parameter_timeline()?.source() != source {
            return None;
        }
        match doc.plan_function(edit) {
            Ok(plan) => Some(plan),
            Err(e) => {
                self.complete_edit(Err(e), cx);
                None
            }
        }
    }
}

impl FunctionEditor {
    pub(super) fn step_button(
        &self,
        row: &GridRow,
        model: &DocumentState,
        address: &Address,
        disabled: bool,
    ) -> Option<AnyElement> {
        use zipzi_core::function::{FunctionEdit as E, StepTarget as T, StepValue as V};
        let (edit, active) = row.step_edit(model, address.at)?;
        let E::SetStep {
            property, value, ..
        } = &edit
        else {
            return None;
        };
        let address = address.clone();
        let owner = self.owner.clone();
        let label = row.label.clone();
        let button = Button::new(SharedString::from(format!("step-value-{}", row.binding)))
            .xsmall()
            .ghost()
            .disabled(disabled);
        let display = |v: String| if active { v } else { "—".into() };
        let button = match (property, value) {
            (T::Attachment { slot }, V::Attachment { placeholder_id }) => {
                let slot = model.slot(slot)?;
                let name = slot
                    .placeholders
                    .iter()
                    .find(|p| Some(&p.id) == placeholder_id.as_ref())
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "∅".into());
                let choices = std::iter::once((None, "∅".to_string()))
                    .chain(
                        slot.placeholders
                            .iter()
                            .map(|p| (Some(p.id.clone()), p.name.clone())),
                    )
                    .collect::<Vec<_>>();
                button
                    .label(display(name))
                    .max_w(compact::rem(96.))
                    .overflow_hidden()
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = compact::menu(menu).scrollable(true);
                        for (id, name) in &choices {
                            let (owner, address, name) =
                                (owner.clone(), address.clone(), name.clone());
                            let mut next = edit.clone();
                            if let E::SetStep { value, .. } = &mut next {
                                *value = V::Attachment {
                                    placeholder_id: id.clone(),
                                };
                            }
                            let key = SharedString::from(format!(
                                "step-attachment-{}",
                                id.as_deref().unwrap_or("hide")
                            ));
                            menu = menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    div().id(key.clone()).test_support().child(name.clone())
                                })
                                .on_click(move |_, w, cx| {
                                    let next = next.clone();
                                    confirm(
                                        owner.clone(),
                                        address.clone(),
                                        String::new(),
                                        String::new(),
                                        Field::Immediate,
                                        move |_| Ok(next.clone()),
                                        w,
                                        cx,
                                    );
                                }),
                            );
                        }
                        menu
                    })
                    .into_any_element()
            }
            (_, V::Order { .. } | V::Sequence { .. }) => {
                let (text, is_frame) = match value {
                    V::Order { value } => (value.to_string(), false),
                    V::Sequence { frame } => (frame.to_string(), true),
                    _ => unreachable!(),
                };
                button
                    .label(display(if is_frame {
                        format!("#{text}")
                    } else {
                        text.clone()
                    }))
                    .on_click(move |_, w, cx| {
                        let edit = edit.clone();
                        confirm(
                            owner.clone(),
                            address.clone(),
                            label.clone(),
                            String::new(),
                            Field::Name(text.clone()),
                            move |s| {
                                let mut edit = edit.clone();
                                if let E::SetStep { value, .. } = &mut edit {
                                    *value = if is_frame {
                                        V::Sequence {
                                            frame: s.trim().parse()?,
                                        }
                                    } else {
                                        V::Order {
                                            value: s.trim().parse()?,
                                        }
                                    };
                                }
                                Ok(edit)
                            },
                            w,
                            cx,
                        );
                    })
                    .into_any_element()
            }
            _ => return None,
        };
        Some(button)
    }

    pub(super) fn scalar_button(
        &self,
        row: &GridRow,
        scalar: GridScalar,
        address: &Address,
        disabled: bool,
    ) -> Button {
        let value = scalar.value;
        let address = address.clone();
        let owner = self.owner.clone();
        let label = row.label.clone();
        Button::new(SharedString::from(format!("joint-cell-{}", row.binding)))
            .ghost()
            .xsmall()
            .label(if scalar.is_absolute() {
                format!("{value:.3}")
            } else {
                format!("{value:+.3}")
            })
            .disabled(disabled)
            .on_click(move |_, w, cx| {
                let scalar = scalar.clone();
                confirm(
                    owner.clone(),
                    address.clone(),
                    label.clone(),
                    t!("timeline.joint_sampling").into_owned(),
                    Field::Number(value, -f32::MAX, f32::MAX),
                    move |s| Ok(scalar.edit(s.parse()?)),
                    w,
                    cx,
                )
            })
    }
}
