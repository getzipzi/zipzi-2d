use super::*;
use crate::panels::toolbar::{PanelToolbar, new_object_button};
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use zipzi_core::state::DocumentState;
use zipzi_editor_core::CommandId;

impl DocumentPanel {
    pub(super) fn skins_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let dialog = window.has_active_dialog(cx);
        let view = owner.read(cx);
        let command = view.editor.command(CommandId::CreateSkin);
        let disabled = view.modal || dialog || !view.editor.command_state(command).enabled;
        let owner = self.owner.clone();
        PanelToolbar::new("skins-toolbar")
            .action(move |_| {
                new_object_button("skins-create", disabled)
                    .accessibility_label(t!("authoring.new_skin"))
                    .tooltip(t!("authoring.new_skin"))
                    .on_click(move |_, window, cx| {
                        _ = owner.update(cx, |view, cx| view.run_invocation(command, window, cx));
                    })
            })
            .into_any_element()
    }

    pub(super) fn skeletal_rows(
        &mut self,
        model: &DocumentState,
        index: &ObjectIndex,
        document: DocumentId,
        inspected: Option<&ObjectRef>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if self.kind == PanelKind::Constraints {
            for id in model.skeletal_constraint_order() {
                let object = ObjectRef::new(ObjectKind::RigConstraint, id);
                rows.push(self.row(
                    index,
                    &object,
                    String::new(),
                    document,
                    inspected == Some(&object),
                    cx,
                ));
            }
        } else {
            for id in model.skin_order() {
                let object = ObjectRef::new(ObjectKind::Skin, id);
                let selected = inspected == Some(&object);
                let detail = if model.skin_settings().default_skin_id.as_ref() == Some(id) {
                    t!("skeletal.default_skin").into_owned()
                } else {
                    String::new()
                };
                rows.push(self.row(index, &object, detail, document, selected, cx));
                if selected {
                    for entry in &model.skin(id).unwrap().entries {
                        let attachment =
                            ObjectRef::new(ObjectKind::RigAttachment, &entry.attachment_id);
                        let target = index
                            .outgoing(&attachment)
                            .find(|edge| {
                                edge.kind == RelationKind::Resource
                                    && edge.target.kind == ObjectKind::Mesh
                            })
                            .map_or_else(|| attachment.clone(), |edge| edge.target.clone());
                        let slot = ObjectRef::new(ObjectKind::Slot, &entry.slot_id);
                        let key = ObjectRef::new(ObjectKind::Placeholder, &entry.placeholder_id);
                        let label = format!(
                            "{} / {} → {}",
                            index.name(&slot),
                            index.name(&key),
                            index.name(&attachment)
                        );
                        self.row_sequence += 1;
                        rows.push(
                            Button::new(SharedString::from(format!(
                                "skin-mapping-{id}-{}",
                                key.id
                            )))
                            .ghost()
                            .small()
                            .justify_start()
                            .flex_shrink_0()
                            .label(label)
                            .tooltip(t!("skeletal.locate_content"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.run(
                                    document,
                                    EditorCommand::Navigate(target.clone()),
                                    window,
                                    cx,
                                )
                            }))
                            .into_any_element(),
                        );
                    }
                }
            }
        }
        if rows.is_empty() {
            rows.push(div().p_3().child(t!("editor.no_items")).into_any_element());
        }
        rows
    }
}
