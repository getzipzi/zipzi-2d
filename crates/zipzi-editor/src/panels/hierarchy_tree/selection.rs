//! Presentation-only cursor and range anchor. Model selection stays in core;
//! ranges use visible rows and never use their indices as object identities.
use super::*;
use zipzi_editor_core::ObjectRef;

#[derive(Default)]
pub(super) struct TreeSelection {
    pub cursor: Option<String>,
    pub clicked_reference: Option<ObjectRef>,
    anchor: Option<ObjectRef>,
    anchor_key: Option<String>,
}

impl TreeSelection {
    pub(super) fn reconcile(&mut self, index: &zipzi_editor_core::ObjectIndex) {
        if self
            .anchor
            .as_ref()
            .is_some_and(|anchor| index.get(anchor).is_none())
        {
            self.anchor = None;
            self.anchor_key = None;
        }
    }
}

impl HierarchyTreePanel {
    pub(crate) fn movement_object(&self) -> Option<ObjectRef> {
        match &self.selection.cursor {
            Some(key) => self
                .rows
                .iter()
                .find(|row| row.influence_bone.is_none() && row.key() == *key)
                .and_then(|row| row.node.reference()),
            None => self
                .rows
                .iter()
                .find(|row| {
                    self.last_selection
                        .as_ref()
                        .is_some_and(|r| row.is_primary(r))
                })
                .and_then(|row| row.node.reference()),
        }
    }

    pub(super) fn select_row(
        &mut self,
        document: DocumentId,
        key: &str,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.document_id != Some(document) || window.has_active_dialog(cx) {
            return;
        }
        let Some(index) = self.rows.iter().position(|row| row.key() == key) else {
            return;
        };
        let reference = self.rows[index].node.reference();
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = owner.read(cx);
        if state.modal || state.editor.is_busy() || state.editor.active_id() != Some(document) {
            return;
        }
        if influences::group_bone(&self.rows[index].node).is_some() {
            self.selection.cursor = Some(key.to_owned());
            self.toggle_expanded(key, cx);
            window.focus(&self.focus, cx);
            return;
        }
        let bone = self.rows[index].influence_bone.clone();
        let picking_bones = state.editor.picking_weight_bones();
        if (bone.is_some() && state.constraint_draft().is_some())
            || (picking_bones
                && reference
                    .as_ref()
                    .is_none_or(|r| r.kind != zipzi_editor_core::ObjectKind::Bone))
        {
            return;
        }
        if self.kind == HierarchyKind::Bone && state.constraint_draft().is_some() {
            owner.update(cx, |view, cx| {
                view.pick_constraint_object(reference.as_ref(), None, modifiers.shift, window, cx)
            });
            window.focus(&self.focus, cx);
            return;
        }
        let selection = state.editor.workspace_selection();
        let anchor = self
            .selection
            .anchor
            .clone()
            .or_else(|| selection.last().cloned())
            .or(reference.clone());
        let objects = reference.as_ref().map(|reference| {
            // The binding picker toggles a single bone without replacing the mesh selection.
            if picking_bones {
                return vec![reference.clone()];
            }
            let anchor_index = if modifiers.shift {
                self.selection
                    .anchor_key
                    .as_ref()
                    .and_then(|key| self.rows.iter().position(|row| row.key() == *key))
                    .or_else(|| {
                        self.rows
                            .iter()
                            .position(|row| anchor.as_ref().is_some_and(|r| row.is_primary(r)))
                    })
            } else {
                None
            };
            selected_objects(
                &self.rows,
                anchor_index,
                index,
                reference,
                selection,
                modifiers.shift,
                crate::settings::primary_modifier(modifiers),
            )
        });
        let ready = owner.update(cx, |state, cx| {
            if !state.prepare_property_inputs(document, window, cx) {
                return false;
            }
            if let Some(objects) = objects {
                let target = bone.filter(|_| {
                    objects.len() == 1
                        && !modifiers.shift
                        && !crate::settings::primary_modifier(modifiers)
                        && state.editor.active_tool() == zipzi_editor_core::ToolId::BoneWeights
                });
                let result = (|| {
                    // Switching bones on the same mesh must preserve the painted vertex selection.
                    if target.is_none() || state.editor.workspace_selection() != objects {
                        state.editor.select_workspace_objects(document, objects)?;
                    }
                    if let Some(bone) = target {
                        state.editor.execute_for(
                            document,
                            zipzi_editor_core::EditorCommand::SetWeightBone(bone),
                        )?;
                    }
                    Ok(())
                })();
                let success = result.is_ok();
                state.complete_edit(result, cx);
                success
            } else {
                true
            }
        });
        if ready {
            self.selection.clicked_reference = self.rows[index]
                .influence_bone
                .as_ref()
                .and(reference.clone());
            if !modifiers.shift {
                self.selection.anchor_key = reference.as_ref().map(|_| key.to_owned());
            }
            self.selection.anchor = if modifiers.shift { anchor } else { reference };
            self.selection.cursor = Some(key.to_owned());
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn tree_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window)
            || event.prefer_character_input
            || cx.has_active_drag()
            || event.keystroke.modifiers.alt
            || event.keystroke.modifiers.control
            || event.keystroke.modifiers.platform
            || window.has_active_dialog(cx)
        {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = owner.read(cx);
        if state.modal || state.editor.is_busy() || state.editor.active_id() != self.document_id {
            return;
        }
        let Some(document) = self.document_id else {
            return;
        };
        let current = self
            .selection
            .cursor
            .as_ref()
            .and_then(|key| self.rows.iter().position(|row| row.key() == *key))
            .or_else(|| {
                self.rows.iter().position(|row| {
                    self.last_selection
                        .as_ref()
                        .is_some_and(|r| row.is_primary(r))
                })
            });
        let next = match event.keystroke.key.as_str() {
            "down" => Some(current.map_or(0, |i| (i + 1).min(self.rows.len().saturating_sub(1)))),
            "up" => {
                Some(current.map_or(self.rows.len().saturating_sub(1), |i| i.saturating_sub(1)))
            }
            "home" => Some(0),
            "end" => self.rows.len().checked_sub(1),
            "enter" => {
                if let Some(i) = current {
                    let key = self.rows[i].key();
                    self.select_row(document, &key, event.keystroke.modifiers, window, cx);
                }
                cx.stop_propagation();
                return;
            }
            "left" | "right" if !event.keystroke.modifiers.shift => {
                if let Some(i) = current {
                    let row = &self.rows[i];
                    let key = row.key();
                    let collapsed = self.collapsed().contains(&key);
                    let right = event.keystroke.key == "right";
                    if row.has_children && collapsed == right {
                        self.selection.cursor = Some(key.clone());
                        self.toggle_expanded(&key, cx);
                        cx.stop_propagation();
                        return;
                    }
                    if right {
                        self.rows
                            .get(i + 1)
                            .filter(|child| child.depth > row.depth)
                            .map(|_| i + 1)
                    } else {
                        (0..i)
                            .rev()
                            .find(|&parent| self.rows[parent].depth < row.depth)
                    }
                } else {
                    None
                }
            }
            _ => return,
        };
        if let Some(i) = next.filter(|&i| i < self.rows.len()) {
            let key = self.rows[i].key();
            if event.keystroke.modifiers.shift
                && influences::group_bone(&self.rows[i].node).is_none()
            {
                self.select_row(document, &key, event.keystroke.modifiers, window, cx);
            } else {
                self.selection.cursor = Some(key);
            }
            self.scroll.scroll_to_item(i, ScrollStrategy::Center);
            cx.notify();
        }
        cx.stop_propagation();
    }
}

fn selected_objects(
    rows: &[VisibleRow],
    anchor: Option<usize>,
    clicked_index: usize,
    clicked: &ObjectRef,
    current: &[ObjectRef],
    range: bool,
    additive: bool,
) -> Vec<ObjectRef> {
    let mut objects = if range {
        let mut objects = if additive {
            current.to_vec()
        } else {
            Vec::new()
        };
        if let Some(a) = anchor {
            for object in rows[a.min(clicked_index)..=a.max(clicked_index)]
                .iter()
                .filter_map(|row| row.node.reference())
            {
                if !objects.contains(&object) {
                    objects.push(object);
                }
            }
        }
        objects
    } else if additive {
        let mut objects = current.to_vec();
        if objects.contains(clicked) {
            objects.retain(|object| object != clicked);
            return objects;
        }
        objects
    } else {
        Vec::new()
    };
    // Core's primary selection is the last member, including reverse ranges.
    objects.retain(|object| object != clicked);
    objects.push(clicked.clone());
    objects
}
