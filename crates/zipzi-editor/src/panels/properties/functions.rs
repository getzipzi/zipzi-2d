//! Read the dependency list on demand, without sampling the program on every redraw.
use super::*;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use zipzi_editor_core::{EditTarget, ObjectKind, PanelKind};

impl PropertiesPanel {
    pub(super) fn function_sources(
        &self,
        state: &EditorView,
        object: &ObjectRef,
    ) -> Option<AnyElement> {
        let editor = &state.editor;
        if !editor.function_editor_enabled() {
            return None;
        }
        let token = editor.inspection_context_token()?;
        let doc = editor.active_id()?;
        let target = editor.edit_target();
        let model = editor.document()?.skeletal_document();
        match target {
            EditTarget::Motion | EditTarget::Result => {
                let p = editor.timeline_projection()?;
                if !p.channels.iter().any(|c| {
                    c.id.object().as_ref() == Some(object) && p.call_field_source(&c.id).is_some()
                }) {
                    return None;
                }
            }
            EditTarget::Character
                if object.kind == ObjectKind::Parameter
                    && model.function_program()?.drives_controls() => {}
            _ => return None,
        }
        let object = object.clone();
        let owner = self.owner.clone();
        Some(
            compact::header_button(Button::new("inspector-function-sources"))
                .label(t!("timeline.dependencies"))
                .dropdown_menu(move |m, _, cx| {
                    let mut menu = compact::menu(m);
                    let Some(host) = owner.upgrade() else {
                        return menu;
                    };
                    let e = &host.read(cx).editor;
                    if e.inspection_context_token() != Some(token) {
                        return menu;
                    }
                    let rows = match e.function_contributions(&object) {
                        Ok(rows) => rows,
                        Err(err) => {
                            return menu.item(PopupMenuItem::new(err.to_string()).disabled(true));
                        }
                    };
                    if rows.is_empty() {
                        return menu.item(
                            PopupMenuItem::new(t!("timeline.no_dependencies").into_owned())
                                .disabled(true),
                        );
                    }
                    for (i, row) in rows.into_iter().enumerate() {
                        let mut label = format!("{}  →  {}", row.source, row.target);
                        if let Some(after) = row.after {
                            if let Some(before) = row.before {
                                label.push_str(&format!("   {before} → {after}"));
                            } else {
                                label.push_str(&format!("   {after}"));
                            }
                        }
                        if let Some(weight) = row.weight {
                            label.push_str(&format!("   × {weight}"));
                        }
                        let owner = owner.clone();
                        let id = SharedString::from(format!("function-source-{i}"));
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(id.clone()).test_support().child(label.clone())
                            })
                            .disabled(
                                target == EditTarget::Result
                                    || (target == EditTarget::Character && row.input.is_none()),
                            )
                            .on_click(move |_, w, cx| {
                                let _ = owner.update(cx, |o, cx| {
                                    if o.editor.inspection_context_token() != Some(token)
                                        || !o.prepare_property_inputs(doc, w, cx)
                                    {
                                        return;
                                    }
                                    let result = match &row.input {
                                        Some(input) => o.editor.open_character_axis(doc, input),
                                        None => o.editor.enter_function(doc, &row.call),
                                    };
                                    if result.is_ok() {
                                        o.show_panel(PanelKind::AnimationTimeline, w, cx);
                                    }
                                    o.complete_edit(result, cx);
                                });
                            }),
                        );
                    }
                    menu
                })
                .into_any_element(),
        )
    }
}
