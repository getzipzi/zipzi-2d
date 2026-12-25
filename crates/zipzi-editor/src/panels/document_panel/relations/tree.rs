//! A branch follows only one direction. Expansion is scoped to the path,
//! so shared descendants can be inspected independently under each parent.
use super::*;
impl DocumentPanel {
    pub(super) fn branch(
        &mut self,
        doc: &Document,
        refs: &ReferenceIndex,
        subject: &Node,
        incoming: bool,
        path: &mut Vec<Node>,
        prefix: &str,
        search: &str,
        items: &mut Vec<(usize, AnyElement)>,
        cx: &Context<Self>,
    ) {
        let neighbors = if incoming {
            refs.incoming(subject)
        } else {
            refs.outgoing(subject)
        };
        for (i, ReferenceRow { node, roles }) in neighbors.into_iter().enumerate() {
            let id = format!("{prefix}-{i}");
            let depth = path.len() - 1;
            let object = if let Node::Object(o) = &node {
                Some(o)
            } else {
                None
            };
            let name = if matches!(node, Node::Character) {
                t!("timeline.character").into_owned()
            } else {
                refs.name(&node)
            };
            let kind = match &node {
                Node::Object(o) => {
                    (crate::properties::provider(o.kind).type_name)(doc, o).to_string()
                }
                Node::Definition(_) => t!("timeline.definitions").into_owned(),
                Node::Rig(_) => t!("editor.asset_shared").into_owned(),
                _ => String::new(),
            };
            let call = roles.iter().find_map(|role| {
                if let ReferenceRole::Call(id) = role {
                    Some(id.clone())
                } else {
                    None
                }
            });
            let mut inputs = vec![];
            let mut tooltip = format!("{name} · {kind}");
            for role in &roles {
                let text = match role {
                    ReferenceRole::Object(k, detail) => format!("{} {detail}", k.label(incoming)),
                    ReferenceRole::Call(id) => format!("{} · {id}", t!("editor.asset_direct")),
                    ReferenceRole::ConstraintInput(channel) => {
                        let field = crate::panels::timeline::constraint_channel_name(*channel);
                        inputs.push(field.clone());
                        field
                    }
                    ReferenceRole::Read => t!("editor.asset_reads").into_owned(),
                    ReferenceRole::Write => t!("editor.asset_writes").into_owned(),
                    ReferenceRole::Registration => t!("editor.asset_registration").into_owned(),
                    ReferenceRole::Rig => t!("editor.asset_shared").into_owned(),
                };
                tooltip.push('\n');
                tooltip.push_str(&text);
            }
            let index = doc.object_index();
            let info = object.and_then(|o| index.get(o));
            let muted = info.is_some_and(|i| i.enabled == Some(false));
            if muted {
                tooltip.push_str(&format!("\n{}", t!("editor.object_disabled")));
            }
            let warning = info.and_then(|i| i.diagnostic.as_ref());
            if let Some(message) = warning {
                tooltip.push('\n');
                tooltip.push_str(message);
            }
            let expandable = !path.contains(&node) && refs.has_neighbors(&node, incoming);
            path.push(node.clone());
            let key = (incoming, path.clone());
            let expanded = expandable && self.content.relations().expanded.contains(&key);
            let mut children = vec![];
            if expanded {
                self.branch(
                    doc,
                    refs,
                    &node,
                    incoming,
                    path,
                    &id,
                    search,
                    &mut children,
                    cx,
                );
            }
            path.pop();
            if children.is_empty()
                && !tooltip.to_lowercase().contains(search)
                && !object.is_some_and(|o| o.id.to_lowercase().contains(search))
            {
                continue;
            }
            let document = self.content.relations().target.as_ref().unwrap().0;
            let mut line = div()
                .flex()
                .items_center()
                .w_full()
                .min_w_0()
                .pl(compact::rem(4. + 14. * depth as f32))
                .h(compact::rem(compact::ROW));
            if expandable {
                line = line.child(
                    compact::header_button(Button::new(SharedString::from(format!("expand-{id}"))))
                        .ghost()
                        .icon(if expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .accessibility_label(name.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let set = &mut this.content.relations().expanded;
                            if !set.remove(&key) {
                                set.insert(key.clone());
                            }
                            cx.notify();
                        })),
                );
            } else {
                line = line.child(div().w(compact::rem(20.)).flex_shrink_0());
            }
            let mut row = div()
                .id(SharedString::from(format!("relation-{id}")))
                .test_support()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .gap_1()
                .pr_1()
                .hover(|s| s.bg(cx.theme().muted))
                .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(muted, |d| d.text_color(cx.theme().muted_foreground))
                        .child(name),
                )
                .child(
                    div()
                        .max_w(compact::rem(88.))
                        .truncate()
                        .text_size(compact::rem(compact::CAPTION))
                        .text_color(cx.theme().muted_foreground)
                        .child(if inputs.is_empty() {
                            kind
                        } else {
                            inputs.join(" · ")
                        }),
                )
                .when(warning.is_some(), |d| {
                    d.child(
                        Icon::new(IconName::TriangleAlert)
                            .xsmall()
                            .text_color(cx.theme().yellow),
                    )
                });
            let host = refs
                .asset(&node)
                .cloned()
                .map(AssetHost::Asset)
                .or_else(|| match object {
                    Some(o) if o.kind == ObjectKind::RigConstraint => {
                        Some(AssetHost::Constraint(o.id.clone()))
                    }
                    Some(o) if o.kind == ObjectKind::Parameter && call.is_some() => {
                        Some(AssetHost::Axis(o.id.clone()))
                    }
                    _ => None,
                });
            if let Some(host) = host {
                let revision = (document, refs.assets.content);
                row = row
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(owner) = this.owner.upgrade()
                            && let Some(panel) =
                                owner.read(cx).dock.as_ref().map(|d| d.assets.clone())
                        {
                            let focus = if incoming {
                                call.as_deref().unwrap_or("")
                            } else {
                                ""
                            };
                            panel.update(cx, |p, cx| {
                                p.open(revision, host.clone(), Some(focus), false, w, cx)
                            });
                        }
                    }));
            } else if let Node::Rig(id) = &node {
                let target = ObjectRef::new(ObjectKind::PhysicsGroup, id);
                row = row
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.run(document, EditorCommand::Navigate(target.clone()), w, cx)
                    }));
            } else if let Some(o) = object.cloned() {
                row = row
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.run(document, EditorCommand::Navigate(o.clone()), w, cx)
                    }));
            }
            let mut element = row.into_any_element();
            if let Some(o) = object {
                element = self.metadata_menu(element, document, o, cx);
            }
            items.push((depth, line.child(element).into_any_element()));
            items.extend(children);
        }
    }
}
