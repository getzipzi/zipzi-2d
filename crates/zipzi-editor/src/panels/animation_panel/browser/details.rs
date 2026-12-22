//! References and management actions for the focused asset.
use super::*;

impl AnimationPanel {
    pub(super) fn asset_details(
        &self,
        rev: Revision,
        index: &AssetIndex,
        row: &AssetRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const PAGE: usize = 12;
        let page = self.content.browse.page;
        let mut panel = div()
            .id("asset-details")
            .test_support()
            .max_h(compact::rem(127.))
            .line_height(compact::rem(18.))
            .overflow_y_scroll()
            .border_t_1()
            .border_color(cx.theme().border)
            .px_1()
            .child(div().font_semibold().child(label(row)));
        let mut groups = vec![];
        if let Some(def) = row.definition.as_deref() {
            let Some(n) = index.direct_count(def) else {
                return panel.child(t!("editor.asset_failed")).into_any_element();
            };
            if let AssetKey::Definition(id) = &row.key {
                let mut actions = div().flex().items_center().gap_1();
                for (key, icon, action) in [
                    (
                        "asset-rename",
                        IconName::Pencil,
                        DefinitionEdit::Rename(id.clone()),
                    ),
                    (
                        "asset-duplicate",
                        IconName::Copy,
                        DefinitionEdit::Duplicate(id.clone()),
                    ),
                    (
                        "asset-delete",
                        IconName::Trash,
                        DefinitionEdit::Delete(id.clone()),
                    ),
                ] {
                    let name = row.name.clone();
                    let locked = matches!(action, DefinitionEdit::Delete(_)) && n > 0;
                    actions = actions.child(
                        compact::header_button(Button::new(key))
                            .ghost()
                            .icon(icon)
                            .disabled(locked)
                            .tooltip(edit_label(&action))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.edit_definition(rev, action.clone(), name.clone(), w, cx)
                            })),
                    );
                }
                panel = panel.child(actions);
                if n > 0 {
                    panel = panel.child(t!("editor.asset_blocked"));
                }
                if let Some(owner) = self.owner.upgrade()
                    && let Some(doc) = owner.read(cx).editor.document()
                {
                    let model = doc.skeletal_document();
                    if let Some(zipzi_core::function::FunctionDef::Composite(body)) =
                        model.function_definition(id)
                        && let Some(template) = model.function_catalog().get(id)
                    {
                        panel = panel.child(format!(
                            "{} · {} / {} / {}",
                            t!("editor.asset_ports"),
                            body.inputs.len(),
                            body.outputs.len(),
                            template.applications.len()
                        ));
                        for port in &body.inputs {
                            panel = panel.child(format!("→ {} · {}", port.name, port.id));
                        }
                        for output in &body.outputs {
                            let name = template.output_names.get(&output.id).unwrap_or(&output.id);
                            panel = panel.child(format!("← {name} · {}", output.id));
                        }
                    }
                }
            }
            groups.push((
                t!("editor.asset_outgoing").into_owned(),
                index.calls(def, false),
            ));
            groups.push((
                format!("{} · {n}", t!("editor.asset_direct")),
                index.calls(def, true),
            ));
            let paths = index.paths(def, page * PAGE, PAGE + 1);
            let mut tools = div().flex().items_center().child(if paths.is_empty() {
                t!("editor.asset_no_path")
            } else {
                t!("editor.asset_paths")
            });
            if page > 0 || paths.len() > PAGE {
                for (key, icon, enabled, to) in [
                    (
                        "asset-prev",
                        IconName::ChevronLeft,
                        page > 0,
                        page.saturating_sub(1),
                    ),
                    (
                        "asset-next",
                        IconName::ChevronRight,
                        paths.len() > PAGE,
                        page + 1,
                    ),
                ] {
                    tools = tools.child(
                        compact::header_button(Button::new(key))
                            .ghost()
                            .icon(icon)
                            .disabled(!enabled)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.content.browse.page = to;
                                cx.notify()
                            })),
                    );
                }
            }
            let mut tools = Some(tools);
            groups.push((String::new(), paths.into_iter().take(PAGE).collect()));
            for (i, (heading, links)) in groups.into_iter().enumerate() {
                if heading.is_empty() {
                    panel = panel.children(tools.take());
                } else if i > 0 || !links.is_empty() {
                    panel =
                        panel.child(div().text_color(cx.theme().muted_foreground).child(heading));
                }
                for (j, link) in links.into_iter().enumerate() {
                    for (k, (host, label)) in link.destinations().enumerate() {
                        let name = if matches!(host, AssetHost::Character) {
                            t!("timeline.character").into_owned()
                        } else {
                            label.to_owned()
                        };
                        let path = if i == 2 { &link.labels } else { &link.path };
                        let title = format!("{name} › {}", path.join(" › "));
                        let host = host.clone();
                        let raw = link.path.join(" › ");
                        let call = if i == 0 {
                            String::new()
                        } else {
                            link.path[0].clone()
                        };
                        panel = panel.child(
                            div()
                                .id(SharedString::from(format!("asset-link-{i}-{j}-{k}")))
                                .test_support()
                                .tooltip(move |w, cx| Tooltip::new(raw.clone()).build(w, cx))
                                .child(title)
                                .when(
                                    !matches!(host, AssetHost::Unknown | AssetHost::Character),
                                    |r| {
                                        r.cursor_pointer().text_color(cx.theme().primary).on_click(
                                            cx.listener(move |this, _, w, cx| {
                                                this.open(
                                                    rev,
                                                    host.clone(),
                                                    Some(&call),
                                                    false,
                                                    w,
                                                    cx,
                                                )
                                            }),
                                        )
                                    },
                                ),
                        );
                    }
                }
            }
        }
        if let AssetKey::Motion(motion) = &row.key {
            let registrations = index
                .rows
                .iter()
                .filter(|r| matches!(&r.key,AssetKey::Motion(m) if m.clip_id==motion.clip_id));
            for (i, entry) in registrations.enumerate() {
                let host = AssetHost::Asset(entry.key.clone());
                panel = panel.child(
                    div()
                        .id(("asset-registration", i))
                        .cursor_pointer()
                        .child(format!(
                            "{} · {}",
                            t!("editor.asset_registration"),
                            label(entry)
                        ))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.open(rev, host.clone(), Some(""), false, w, cx)
                        })),
                );
            }
        }
        for (i, (object, name, write)) in index.relations(&row.key).iter().enumerate() {
            let host = AssetHost::Object(object.clone());
            let direction = if *write {
                t!("editor.asset_writes")
            } else {
                t!("editor.asset_reads")
            };
            panel = panel.child(
                div()
                    .id(("asset-object", i))
                    .test_support()
                    .cursor_pointer()
                    .text_color(cx.theme().primary)
                    .child(format!("{direction} · {name}"))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open(rev, host.clone(), Some(""), false, w, cx)
                    })),
            );
        }
        if let AssetKey::Physics(id) = &row.key {
            let root = index.rigs.get(id).unwrap_or(id);
            for other in &index.rows {
                if let AssetKey::Physics(k) = &other.key
                    && k != id
                    && index.rigs.get(k).unwrap_or(k) == root
                {
                    let host = AssetHost::Asset(other.key.clone());
                    panel = panel.child(
                        compact::button(Button::new(SharedString::from(format!("shared-rig-{k}"))))
                            .ghost()
                            .label(format!("{} · {}", t!("editor.asset_shared"), other.name))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.open(rev, host.clone(), Some(""), false, w, cx)
                            })),
                    );
                }
            }
        }
        panel.into_any_element()
    }
}

fn edit_label(action: &DefinitionEdit) -> String {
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
