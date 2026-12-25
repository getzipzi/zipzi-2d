use super::*;
pub(super) fn edit_label(action: &DefinitionEdit) -> String {
    match action {
        DefinitionEdit::Create => t!("editor.asset_create_function"),
        DefinitionEdit::Rename(_) => t!("editor.asset_rename"),
        DefinitionEdit::Duplicate(_) => t!("editor.asset_duplicate"),
        DefinitionEdit::Delete(_) => t!("editor.asset_delete"),
    }
    .into_owned()
}
impl AnimationPanel {
    pub(super) fn edit_definition(
        &self,
        rev: Revision,
        action: DefinitionEdit,
        name: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::input::{Input, InputState};
        let owner = self.owner.clone();
        let delete = matches!(action, DefinitionEdit::Delete(_));
        let input = cx.new(|cx| InputState::new(w, cx).default_value(name.clone()));
        w.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let action = action.clone();
            let input = input.clone();
            dialog
                .confirm()
                .title(edit_label(&action))
                .when(delete, |d| d.child(name.clone()))
                .when(!delete, |d| {
                    d.child(Input::new(&input).id("asset-function-name"))
                })
                .on_ok(move |_, w, cx| {
                    let name = input.read(cx).value().trim().to_owned();
                    if !delete && name.is_empty() {
                        return false;
                    }
                    let action = action.clone();
                    let owner = owner.clone();
                    w.defer(cx, move |w, cx| {
                        _ = owner.update(cx, |o, cx| {
                            let (id, content) = rev;
                            if o.editor.active_id() != Some(id)
                                || !o.prepare_property_inputs(id, w, cx)
                                || o.editor
                                    .document()
                                    .is_none_or(|d| d.asset_index().content != content)
                            {
                                return;
                            }
                            let open = matches!(
                                action,
                                DefinitionEdit::Create | DefinitionEdit::Duplicate(_)
                            );
                            let result = o
                                .editor
                                .edit_definition_asset(id, action, &name)
                                .and_then(|new| {
                                    if open {
                                        o.editor.open_function_definition(id, &new)?;
                                        o.show_panel(PanelKind::FunctionEditor, w, cx);
                                    }
                                    Ok(())
                                });
                            o.complete_edit(result, cx);
                        });
                    });
                    true
                })
        });
    }
}
