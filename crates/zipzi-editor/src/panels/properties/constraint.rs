use super::*;
use crate::authoring::{
    AuthoringContext,
    constraints::{
        audition,
        fields::{self, FieldTarget, Reference},
        management,
    },
};
use gpui_kit::assets::IconName;
use zipzi_core::skeleton::{ConstraintKind, RigConstraint};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ConstraintRow {
    Function,
    Reference(Reference),
    Skin,
    Path,
    Physics,
    Mappings,
}
impl ConstraintRow {
    pub(super) fn rows(c: &RigConstraint) -> Vec<Self> {
        if matches!(c.kind, ConstraintKind::Function { .. }) {
            return vec![Self::Function, Self::Skin];
        }
        let mut rows = (0..c.bones.len())
            .map(|i| Self::Reference(Reference::Bone(i)))
            .collect::<Vec<_>>();
        if !matches!(c.kind, ConstraintKind::Physics(_)) {
            rows.push(Self::Reference(Reference::Target));
        }
        if matches!(
            c.kind,
            ConstraintKind::Slider {
                source: zipzi_core::skeleton::SliderSource::Bone { .. },
                ..
            }
        ) {
            rows.push(Self::Reference(Reference::Driver));
        }
        rows.push(Self::Skin);
        match c.kind {
            ConstraintKind::Transform { ref mappings, .. } if mappings.is_empty() => {
                rows.push(Self::Mappings)
            }
            ConstraintKind::Path { .. } => rows.push(Self::Path),
            ConstraintKind::Physics(_) => rows.push(Self::Physics),
            _ => {}
        }
        rows
    }
    pub(super) fn key(self) -> String {
        match self {
            Self::Function => "constraint-function".into(),
            Self::Reference(r) => r.key(),
            Self::Skin => "constraint-skins".into(),
            Self::Path => "constraint-active-path".into(),
            Self::Physics => "constraint-audition".into(),
            Self::Mappings => "constraint-mapping-add".into(),
        }
    }
}
impl PropertiesPanel {
    pub(super) fn constraint_row(
        &self,
        row: ConstraintRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        owner.update(cx, |view, cx| {
            let Some(context) = AuthoringContext::capture(&view.editor) else {
                return div().into_any_element();
            };
            let Some(target) = &self.target else {
                return div().into_any_element();
            };
            let doc = view.editor.document().unwrap();
            let model = doc.skeletal_document();
            let Some(record) = model.skeletal_constraint(&target.object.id) else {
                return div().into_any_element();
            };
            let disabled = self.disabled || window.has_active_dialog(cx);
            let field = FieldTarget::new(context, record);
            let owner = owner.downgrade();
            let controls = match row {
                ConstraintRow::Function => {
                    let key = record.id.clone();
                    let function = record.target.clone();
                    let button = compact::button(Button::new("constraint-function-edit"))
                        .disabled(disabled)
                        .label(function.clone())
                        .on_click(move |_, w, cx| {
                            crate::authoring::constraints::function::open(
                                owner.clone(),
                                context,
                                &function,
                                Some(&key),
                                None,
                                w,
                                cx,
                            );
                        });
                    compact::property_row(t!("skeletal.constraint_function"), button, cx)
                        .into_any_element()
                }
                ConstraintRow::Reference(r) => {
                    fields::reference_row(r, &field, doc, owner, disabled, window, cx)
                }
                ConstraintRow::Mappings => fields::mapping_actions(field, owner, disabled, cx),
                ConstraintRow::Skin => compact::property_row(
                    t!("skeletal.skin"),
                    management::skin_menu(owner, doc, context, &record.id, disabled),
                    cx,
                )
                .into_any_element(),
                ConstraintRow::Physics => compact::property_row(
                    t!("editor.physics"),
                    audition::buttons(
                        owner,
                        context,
                        &record.id,
                        view.audition_active().is_some(),
                        disabled,
                    ),
                    cx,
                )
                .into_any_element(),
                ConstraintRow::Path => {
                    let active = model.setup_path_member(&record.target);
                    let name = active.map_or_else(
                        || t!("skeletal.slot_without_path").into_owned(),
                        |m| m.name().to_owned(),
                    );
                    let object = target.object.clone();
                    let new = active.is_none();
                    let label = t!(if new {
                        "skeletal.new_path"
                    } else {
                        "skeletal.edit_path"
                    });
                    let actions = div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(compact::rem(compact::GAP))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .child(
                            compact::button(Button::new("constraint-edit-active-path"))
                                .ghost()
                                .icon(if new {
                                    IconName::Plus
                                } else {
                                    IconName::Pencil
                                })
                                .tooltip(label.clone())
                                .accessibility_label(label)
                                .disabled(disabled)
                                .on_click(move |_, window, cx| {
                                    _ = owner.update(cx, |v, cx| {
                                        v.edit_path_shape(context, &object, new, window, cx)
                                    });
                                }),
                        );
                    compact::property_row(t!("skeletal.active_path"), actions, cx)
                        .id("constraint-active-path")
                        .into_any_element()
                }
            };
            div()
                .w_full()
                .pr(compact::rem(compact::PADDING))
                .child(controls)
                .into_any_element()
        })
    }
}
