use super::*;

impl AnimationMotionsPanel {
    pub(super) fn list_rows(
        &mut self,
        id: DocumentId,
        document: &zipzi_editor_core::Document,
        state: &EditorView,
        catalog: &zipzi_editor_core::AnimationCatalog,
        location: Option<ObjectRef>,
        disabled: bool,
    ) -> ResourceRows {
        let animation = state.editor.animation().unwrap();
        let mut counts = HashMap::new();
        for r in &catalog.motions {
            *counts.entry(&r.name).or_insert(0) += 1;
        }
        let revision = document.asset_index().content;
        let selection = state.editor.object_clipboard_selection(
            zipzi_editor_core::CommandTarget::AnimationLibrary {
                document: id,
                section: zipzi_editor_core::AssetKind::Motions,
            },
        );
        let mut selected_rows: HashSet<_> = selection.iter().map(|o| o.id.as_str()).collect();
        for row in selection.iter().filter(|o| o.kind == ObjectKind::Motion) {
            if let Some(entry) = catalog
                .motions
                .iter()
                .find(|r| r.selection.clip_id == row.id)
                .and_then(|r| r.selection.entry.as_deref())
            {
                selected_rows.insert(entry);
            }
        }
        let active_asset = state.editor.active_asset();
        let active_duration = animation.motion.as_ref().and_then(|motion| {
            document
                .motion_duration(&motion.clip_id)
                .map(|duration| (motion.clip_id.as_str(), duration))
        });
        let mut rows: Vec<RenderRow> = Vec::new();
        let mut choices = Vec::new();
        let mut selected_cursor = None;
        let mut row_index = 0;
        // Resolve and expand before emitting any rows: locating a later
        // registration must not omit its preceding siblings for one frame.
        // Clip-only locations choose one registration, preserving its cursor.
        let located_motion = location.as_ref().and_then(|object| {
            catalog.motions.iter().position(|resource| {
                object.id == resource.selection.clip_id
                    || resource.selection.entry.as_ref() == Some(&object.id)
            })
        });
        if let Some(index) = located_motion {
            self.list
                .view
                .collapsed
                .remove(&catalog.motions[index].group_id);
        }
        let groups: Vec<_> = document
            .motion_groups()
            .iter()
            .map(|g| {
                (
                    Some(g.id.clone()),
                    if g.name.trim().is_empty() {
                        t!("workspace.unnamed_group").into_owned()
                    } else {
                        g.name.clone()
                    },
                )
            })
            .chain(std::iter::once((
                None,
                t!("workspace.ungrouped").into_owned(),
            )))
            .collect();
        let mut grouped = HashMap::<Option<String>, Vec<_>>::new();
        for (index, resource) in catalog.motions.iter().enumerate() {
            grouped
                .entry(resource.group_id.clone())
                .or_default()
                .push((index, resource));
        }
        for (group_index, (group, group_name)) in groups.into_iter().enumerate() {
            let members = grouped.remove(&group).unwrap_or_default();
            if group.is_none() && members.is_empty() && document.motion_groups().is_empty() {
                continue;
            }
            let located = location.as_ref().is_some_and(|object| {
                group
                    .as_ref()
                    .is_some_and(|g| object.kind == ObjectKind::MotionGroup && object.id == *g)
                    || members.iter().any(|(_, r)| {
                        object.id == r.selection.clip_id
                            || r.selection.entry.as_ref() == Some(&object.id)
                    })
            });
            if located {
                self.list.view.collapsed.remove(&group);
            }
            let expanded = group.is_none() || !self.list.view.collapsed.contains(&group);
            if group.is_some() {
                let key = group.clone();
                let object = group
                    .as_ref()
                    .map(|id| ObjectRef::new(ObjectKind::MotionGroup, id));
                let cursor = choices.len();
                if let Some(object) = &object {
                    if selected_rows.contains(object.id.as_str()) {
                        selected_cursor = Some(cursor);
                    }
                    if location.as_ref() == Some(object) {
                        self.list.view.focused = Some(object.clone());
                        self.list
                            .view
                            .scroll
                            .scroll_to_item_strict(row_index, ScrollStrategy::Top);
                    }
                    choices.push((row_index, Choice::Inspect(object.clone())));
                }
                let selected = object
                    .as_ref()
                    .is_some_and(|o| selected_rows.contains(o.id.as_str()));
                let group_name = group_name.clone();
                rows.push(Box::new(move |panel, _, cx| {
                    let object = object.clone();
                    let key = key.clone();
                    let item = object
                        .clone()
                        .map(SortItem::Resource)
                        .unwrap_or(SortItem::ResourceRoot { motion: true });
                    let weak = cx.weak_entity();
                    let expand: sorting::ExpandTarget = std::rc::Rc::new(move |item, _, cx| {
                        if let SortItem::Resource(object) = item {
                            let _ = weak.update(cx, |p, cx| {
                                if p.content
                                    .resources_mut()
                                    .view
                                    .collapsed
                                    .remove(&Some(object.id.clone()))
                                {
                                    cx.notify();
                                }
                            });
                        }
                    });
                    let mut header = div()
                        .id(("animation-motion-group-header", group_index))
                        .test_support()
                        .role(gpui::Role::Group)
                        .aria_label(group_name.clone())
                        .aria_expanded(expanded)
                        .aria_selected(selected)
                        .map(|e| group_header::row_style(e, 0, cx))
                        .map(|e| {
                            sorting::drop_target(e, &panel.sorting, item.clone(), Some(expand), cx)
                        })
                        .map(|e| {
                            sorting::drag_source(
                                e,
                                &panel.sorting,
                                id,
                                item,
                                group_name.clone(),
                                !disabled && object.is_some(),
                            )
                        })
                        .child(
                            Button::new(("animation-motion-group", group_index))
                                .rounded(ButtonRounded::None)
                                .icon(if expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .ghost()
                                .xsmall()
                                .h_full()
                                .disabled(disabled)
                                .accessibility_label(group_name.clone())
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    if !panel.content.resources_mut().view.collapsed.remove(&key) {
                                        panel
                                            .content
                                            .resources_mut()
                                            .view
                                            .collapsed
                                            .insert(key.clone());
                                    }
                                    cx.notify();
                                })),
                        );
                    let label = group_name.clone();
                    let object_for_click = object.clone();
                    header = header.child(
                        Button::new(("animation-motion-group-name", group_index))
                            .rounded(ButtonRounded::None)
                            .icon(IconName::Folder)
                            .ghost()
                            .xsmall()
                            .h_full()
                            .flex_1()
                            .min_w_0()
                            .justify_start()
                            .disabled(disabled || object.is_none())
                            .accessibility_label(label.clone())
                            .child(
                                div()
                                    .id(("animation-motion-group-label", group_index))
                                    .test_support()
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(label),
                            )
                            .on_click(cx.listener(
                                move |panel, event: &gpui::ClickEvent, window, cx| {
                                    if let Some(object) = &object_for_click {
                                        panel.content.resources_mut().view.cursor = Some(cursor);
                                        panel.choose(
                                            id,
                                            Choice::Inspect(object.clone()),
                                            event.modifiers(),
                                            false,
                                            window,
                                            cx,
                                        );
                                    }
                                },
                            )),
                    );
                    if let Some(object) = object {
                        authoring::row_menu(header, panel.owner.clone(), id, object)
                            .into_any_element()
                    } else {
                        header.into_any_element()
                    }
                }));
                row_index += 1;
            }
            if !expanded {
                continue;
            }
            for (index, resource) in members {
                let located = location.as_ref().is_some_and(|object| {
                    object.id == resource.selection.clip_id
                        || resource.selection.entry.as_ref() == Some(&object.id)
                });
                let selected = if selection.is_empty() {
                    matches!(&active_asset,Some(zipzi_editor_core::AssetKey::Motion(m))if m==&resource.selection)
                } else {
                    resource
                        .selection
                        .entry
                        .as_deref()
                        .is_some_and(|id| selected_rows.contains(id))
                };
                if selected {
                    selected_cursor = Some(choices.len());
                }
                let cursor = choices.len();
                if located {
                    self.list.view.cursor = Some(cursor);
                    self.list.view.focused =
                        Some(Choice::Motion(resource.selection.clone()).object());
                    self.list
                        .view
                        .scroll
                        .scroll_to_item_strict(row_index, ScrollStrategy::Top);
                }
                choices.push((row_index, Choice::Motion(resource.selection.clone())));
                row_index += 1;
                let duration = active_duration
                    .filter(|(clip, _)| *clip == resource.selection.clip_id)
                    .map_or(resource.duration, |(_, duration)| duration);
                let duplicate = counts[&resource.name] > 1;
                let resource = resource.clone();
                let depth = usize::from(group.is_some());
                rows.push(Box::new(move |panel, window, cx| {
                    let resource = &resource;
                    let theme = cx.theme().clone();
                    let selection = resource.selection.clone();
                    let playable = resource.playable();
                    let mut hint =
                        format!("{} · {}", resource.name, motion_info(resource).join(" · "));
                    if let Some(sound) = &resource.sound {
                        hint.push_str(&format!(" · {sound}"));
                    }
                    if playable {
                        hint.push_str(&format!(" · {}", t!("workspace.double_click_to_play")));
                    }
                    let mut row = panel
                        .resource_row(
                            ("animation-motion", index),
                            selected,
                            cursor,
                            disabled,
                            window,
                            cx,
                        )
                        .pl(group_header::left_padding(depth))
                        .child(panel.links_button(
                            id,
                            revision,
                            zipzi_editor_core::AssetKey::Motion(selection.clone()),
                            index,
                            cx,
                        ))
                        .test_support()
                        .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(if duplicate {
                                    format!("{} #{}", resource.name, resource.entry_index + 1)
                                } else {
                                    resource.name.clone()
                                }),
                        );
                    row = row.child(
                        div()
                            .flex_shrink_0()
                            .font_features(FontFeatures(std::sync::Arc::new(vec![(
                                "tnum".into(),
                                1,
                            )])))
                            .text_color(theme.muted_foreground)
                            .child(if resource.playable() {
                                format!("{duration:.2} s")
                            } else {
                                "—".into()
                            }),
                    );
                    if !resource.playable() || resource.sound.is_some() {
                        let warning = if !resource.playable() {
                            t!("workspace.invalid_duration")
                        } else {
                            t!("workspace.sound_unsupported")
                        };
                        row = row.child(
                            div()
                                .id(("animation-motion-warning", index))
                                .tooltip(move |window, cx| {
                                    Tooltip::new(warning.clone().into_owned()).build(window, cx)
                                })
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .xsmall()
                                        .text_color(theme.yellow),
                                ),
                        );
                    }
                    let object = ObjectRef::new(
                        ObjectKind::MotionRegistration,
                        resource.selection.entry.as_ref().unwrap(),
                    );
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
                    authoring::row_menu(
                        row.on_click(cx.listener(
                            move |panel, event: &gpui::ClickEvent, window, cx| {
                                panel.content.resources_mut().view.cursor = Some(cursor);
                                panel.choose(
                                    id,
                                    Choice::Motion(selection.clone()),
                                    event.modifiers(),
                                    playable && event.click_count() == 2,
                                    window,
                                    cx,
                                );
                            },
                        )),
                        panel.owner.clone(),
                        id,
                        object,
                    )
                    .into_any_element()
                }));
            }
        }
        ResourceRows {
            rows,
            choices,
            selected_cursor,
        }
    }
}
