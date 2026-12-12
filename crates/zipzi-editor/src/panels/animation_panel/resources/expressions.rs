use super::*;

impl AnimationExpressionsPanel {
    pub(super) fn list_rows(
        &mut self,
        id: DocumentId,
        state: &EditorView,
        catalog: &zipzi_editor_core::AnimationCatalog,
        location: Option<ObjectRef>,
        disabled: bool,
    ) -> ResourceRows {
        let animation = state.editor.animation().unwrap();
        let selection = state.editor.object_clipboard_selection(
            zipzi_editor_core::CommandTarget::AnimationLibrary {
                document: id,
                panel: PanelKind::AnimationExpressions,
            },
        );
        let selected_rows: HashSet<_> = selection
            .iter()
            .filter(|o| o.kind == ObjectKind::Expression)
            .map(|o| o.id.as_str())
            .collect();
        let mut rows: Vec<RenderRow> = Vec::new();
        let mut choices = Vec::new();
        let mut selected_cursor = None;
        let mut row_index = 0;
        for (index, resource) in catalog.expressions.iter().enumerate() {
            let selected = if selected_rows.is_empty() {
                animation.preview_expression() == Some(resource.id.as_str())
            } else {
                selected_rows.contains(resource.id.as_str())
            };
            let active = state
                .displayed_animation()
                .is_some_and(|frame| frame.active_expressions.contains(&resource.id));
            let valid = resource.unresolved_targets.is_empty();
            let cursor = choices.len();
            if location
                .as_ref()
                .is_some_and(|object| object.id == resource.id)
            {
                self.list.view.cursor = Some(cursor);
                self.list.view.focused = Some(ObjectRef::new(ObjectKind::Expression, &resource.id));
                self.list
                    .view
                    .scroll
                    .scroll_to_item_strict(row_index, ScrollStrategy::Top);
            }

            if selected {
                selected_cursor = Some(cursor);
            }
            choices.push((row_index, Choice::Expression(resource.id.clone())));
            row_index += 1;
            let resource = resource.clone();
            rows.push(Box::new(move |panel, window, cx| {
                let resource = &resource;
                let theme = cx.theme().clone();
                let expression = resource.id.clone();
                let hint = if valid {
                    format!("{} · {}", resource.name, expression_info(resource))
                } else {
                    format!(
                        "{}: {}",
                        t!("workspace.unresolved_targets"),
                        resource.unresolved_targets.join(", ")
                    )
                };
                let row = panel
                    .resource_row(
                        ("animation-expression", index),
                        selected,
                        cursor,
                        disabled,
                        window,
                        cx,
                    )
                    .test_support()
                    .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(resource.name.clone()),
                    )
                    .when(!valid, |row| {
                        row.child(
                            div()
                                .id(("animation-expression-warning", index))
                                .test_support()
                                .flex_shrink_0()
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .xsmall()
                                        .text_color(theme.yellow),
                                ),
                        )
                    })
                    .when(active, |row| {
                        row.child(
                            div()
                                .id(("animation-expression-active", index))
                                .test_support()
                                .flex_shrink_0()
                                .aria_label(t!("workspace.expression_active").into_owned())
                                .tooltip(|window, cx| {
                                    Tooltip::new(t!("workspace.expression_active").into_owned())
                                        .build(window, cx)
                                })
                                .child(Icon::new(IconName::Eye).xsmall().text_color(theme.primary)),
                        )
                    })
                    .on_click(
                        cx.listener(move |panel, event: &gpui::ClickEvent, window, cx| {
                            panel.content.resources_mut().view.cursor = Some(cursor);
                            panel.choose(
                                id,
                                Choice::Expression(expression.clone()),
                                event.modifiers(),
                                false,
                                window,
                                cx,
                            );
                        }),
                    );
                let object = ObjectRef::new(ObjectKind::Expression, &resource.id);
                let row = sorting::drop_target(
                    row,
                    &panel.sorting,
                    SortItem::Resource(object.clone()),
                    None,
                    cx,
                );
                let row = sorting::drag_source(
                    row,
                    &panel.sorting,
                    id,
                    SortItem::Resource(object.clone()),
                    resource.name.clone(),
                    !disabled,
                );
                authoring::row_menu(row, panel.owner.clone(), id, object).into_any_element()
            }));
        }
        ResourceRows {
            rows,
            choices,
            selected_cursor,
        }
    }
}
