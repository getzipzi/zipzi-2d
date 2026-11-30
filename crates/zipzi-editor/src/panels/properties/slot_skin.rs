use super::*;
use crate::ui::color_picker::{ColorField, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use zipzi_core::skeleton::Skeleton;
use zipzi_core::state::DocumentState;
use zipzi_editor_core::{EditorCommand, ObjectKind};
use zipzi_sdk::{RigEdit, SkinMappingTarget};

pub(super) const OTHER_PLACEHOLDERS: &str = "skin-other-placeholders";

#[derive(Clone, PartialEq, Eq)]
pub(super) enum RigRow {
    Placeholder(String),
    Order(String),
    Color(String),
    Activation(String),
    MeshSlot(String),
    ReleaseMesh(String),
    Mapping {
        skin: String,
        slot: String,
        placeholder: String,
    },
}

impl RigRow {
    pub(super) fn for_object(
        object: &ObjectRef,
        rig: &Skeleton,
        model: &DocumentState,
    ) -> Vec<Row> {
        match object.kind {
            ObjectKind::Mesh => {
                if let Some(a) = model.attachment_for_mesh(&object.id) {
                    vec![
                        Row::Rig(Self::MeshSlot(object.id.clone())),
                        Row::Rig(Self::ReleaseMesh(a.id.clone())),
                    ]
                } else if model.mesh(&object.id).is_some_and(|mesh| {
                    rig.slots
                        .iter()
                        .any(|s| rig.slot_part(&s.id) == Some(mesh.part_id.as_str()))
                }) {
                    vec![Row::Rig(Self::MeshSlot(object.id.clone()))]
                } else {
                    vec![]
                }
            }
            ObjectKind::Slot => vec![
                Row::Rig(Self::Placeholder(object.id.clone())),
                Row::Rig(Self::Color(object.id.clone())),
                Row::Rig(Self::Order(object.id.clone())),
            ],
            ObjectKind::RigAttachment
                if rig
                    .attachments
                    .iter()
                    .any(|a| a.id == object.id && !a.mesh_id.is_empty()) =>
            {
                vec![Row::Rig(Self::ReleaseMesh(object.id.clone()))]
            }
            _ => vec![],
        }
    }
    pub(super) fn skin_rows(model: &DocumentState, id: &str, other_collapsed: bool) -> Vec<Row> {
        let Some(skin) = model.skin(id) else {
            return Vec::new();
        };
        let mapped: std::collections::HashSet<_> = skin
            .entries
            .iter()
            .map(|entry| entry.placeholder_id.as_str())
            .collect();
        let mut rows = vec![Row::Rig(Self::Activation(id.to_owned()))];
        let mut other_rows = Vec::new();
        let mut other_count = 0;
        for slot in model.slot_order().iter().filter_map(|id| model.slot(id)) {
            for p in &slot.placeholders {
                let row = || {
                    Row::Rig(Self::Mapping {
                        skin: id.to_owned(),
                        slot: slot.id.clone(),
                        placeholder: p.id.clone(),
                    })
                };
                if mapped.contains(p.id.as_str()) {
                    rows.push(row());
                } else {
                    other_count += 1;
                    if !other_collapsed {
                        other_rows.push(row());
                    }
                }
            }
        }
        if other_count > 0 {
            rows.push(Row::Group {
                key: OTHER_PLACEHOLDERS.into(),
                label: format!("{} ({other_count})", t!("skeletal.other_placeholders")),
                collapsed: other_collapsed,
            });
            rows.extend(other_rows);
        }
        rows
    }
    pub(super) fn id(&self) -> String {
        match self {
            Self::MeshSlot(id) => format!("mesh-slot-{id}"),
            Self::ReleaseMesh(id) => format!("release-mesh-{id}"),
            Self::Placeholder(id) => format!("slot-placeholder-{id}"),
            Self::Color(id) => format!("slot-color-{id}"),
            Self::Order(id) => format!("slot-order-{id}"),
            Self::Activation(id) => format!("skin-activate-{id}"),
            Self::Mapping {
                skin, placeholder, ..
            } => format!("skin-map-{skin}-{placeholder}"),
        }
    }
    fn labels(&self, rig: &Skeleton) -> Option<(String, String)> {
        match self {
            Self::MeshSlot(mesh) => Some((
                t!("skeletal.slot").into_owned(),
                rig.attachments
                    .iter()
                    .find(|a| a.mesh_id == *mesh)
                    .and_then(|a| rig.slots.iter().find(|s| s.id == a.slot_id))
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| t!("skeletal.add_to_slot").into_owned()),
            )),
            Self::Placeholder(id) => {
                let slot = rig.slots.iter().find(|s| s.id == *id)?;
                let value = slot
                    .placeholders
                    .iter()
                    .find(|p| Some(&p.id) == slot.setup_placeholder_id.as_ref())
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| t!("skeletal.empty_slot").into_owned());
                Some((t!("skeletal.setup_placeholder").into_owned(), value))
            }
            Self::Order(id) => Some((
                t!("skeletal.slot_order").into_owned(),
                (rig.slots.iter().position(|s| s.id == *id)? + 1).to_string(),
            )),
            Self::Mapping {
                skin,
                slot,
                placeholder,
            } => {
                let slot = rig.slots.iter().find(|s| s.id == *slot)?;
                let p = slot.placeholders.iter().find(|p| p.id == *placeholder)?;
                let skin = rig.skins.iter().find(|s| s.id == *skin)?;
                let name = skin
                    .entries
                    .iter()
                    .find(|e| e.placeholder_id == p.id)
                    .and_then(|e| rig.attachments.iter().find(|a| a.id == e.attachment_id))
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| mapping_default(rig, &skin.id));
                Some((format!("{} / {}", slot.name, p.name), name))
            }
            Self::ReleaseMesh(_) | Self::Activation(_) | Self::Color(_) => None,
        }
    }

    fn choices(&self, model: &DocumentState) -> Vec<(String, bool, RigEdit)> {
        let Some(rig) = model.rig() else {
            return vec![];
        };
        match self {
            Self::MeshSlot(mesh) => {
                let Some(m) = model.mesh(mesh) else {
                    return vec![];
                };
                let mut choices = Vec::new();
                for slot in &rig.slots {
                    if rig.slot_part(&slot.id) != Some(m.part_id.as_str()) {
                        continue;
                    }
                    let mut add = |skin: Option<&str>, label: String| {
                        if model.slot_candidate_mapping(slot, skin).is_ok() {
                            choices.push((
                                label,
                                false,
                                RigEdit::AddMeshToSlot {
                                    mesh: mesh.clone(),
                                    slot: slot.id.clone(),
                                    skin: skin.map(str::to_owned),
                                },
                            ));
                        }
                    };
                    if rig.default_skin_id.is_none() && !rig.skins.is_empty() {
                        for skin in &rig.skins {
                            add(Some(&skin.id), format!("{} / {}", slot.name, skin.name));
                        }
                    } else {
                        add(None, slot.name.clone());
                    }
                }
                choices
            }
            Self::Placeholder(id) => {
                let Some(s) = rig.slots.iter().find(|s| s.id == *id) else {
                    return vec![];
                };
                std::iter::once((t!("skeletal.empty_slot").into_owned(), None))
                    .chain(
                        s.placeholders
                            .iter()
                            .map(|p| (p.name.clone(), Some(p.id.clone()))),
                    )
                    .map(|(label, p)| {
                        (
                            label,
                            s.setup_placeholder_id == p,
                            RigEdit::SetSlotPlaceholder {
                                slot: id.clone(),
                                placeholder: p,
                            },
                        )
                    })
                    .collect()
            }
            Self::Order(id) => rig
                .slots
                .iter()
                .enumerate()
                .map(|(index, s)| {
                    (
                        format!("{} · {}", index + 1, s.name),
                        s.id == *id,
                        RigEdit::SetSlotOrder {
                            slot: id.clone(),
                            index,
                        },
                    )
                })
                .collect(),
            Self::Mapping {
                skin,
                slot,
                placeholder,
            } => {
                let current = rig
                    .skins
                    .iter()
                    .find(|s| s.id == *skin)
                    .and_then(|s| s.entries.iter().find(|e| e.placeholder_id == *placeholder))
                    .map(|e| &e.attachment_id);
                let edit = |target| RigEdit::SetSkinMapping {
                    skin: skin.clone(),
                    slot: slot.clone(),
                    placeholder: placeholder.clone(),
                    target,
                };
                let mut choices = vec![(mapping_default(rig, skin), current.is_none(), edit(None))];
                let mut owned = std::collections::HashSet::new();
                for a in &rig.attachments {
                    if a.slot_id == *slot
                        || !rig.can_transfer_attachment(
                            a,
                            zipzi_core::evaluation::EvaluationModel::attachment_has_animated_positions(
                                model, rig, a,
                            ),
                        )
                    {
                        owned.insert(a.mesh_id.as_str());
                    }
                    if a.slot_id == *slot {
                        choices.push((
                            a.name.clone(),
                            current == Some(&a.id),
                            edit(Some(SkinMappingTarget::Attachment(a.id.clone()))),
                        ));
                    }
                }
                for id in model
                    .mesh_order()
                    .iter()
                    .filter(|id| !owned.contains(id.as_str()))
                {
                    let m = model.mesh(id).unwrap();
                    if Some(m.part_id.as_str()) == rig.slot_part(slot) {
                        choices.push((
                            m.name.clone(),
                            false,
                            edit(Some(SkinMappingTarget::Mesh(m.id.clone()))),
                        ));
                    }
                }
                choices
            }
            Self::ReleaseMesh(_) | Self::Activation(_) | Self::Color(_) => vec![],
        }
    }
}

fn mapping_default(rig: &Skeleton, skin: &str) -> String {
    if rig.default_skin_id.as_deref() == Some(skin) {
        t!("skeletal.unmapped").into_owned()
    } else {
        t!("skeletal.inherit_mapping").into_owned()
    }
}

fn apply(
    owner: &WeakEntity<EditorView>,
    doc: DocumentId,
    command: EditorCommand,
    window: &mut Window,
    cx: &mut App,
) {
    let _ = owner.update(cx, |v, cx| {
        if v.editor.active_id() == Some(doc) && v.prepare_property_inputs(doc, window, cx) {
            let result = v.editor.execute_for(doc, command);
            v.complete_edit(result, cx);
        }
    });
}

pub(super) struct SlotColorControl {
    key: (DocumentId, String, u64),
    state: Entity<ColorPickerState>,
    _subscription: Subscription,
}

impl PropertiesPanel {
    pub(super) fn focused_slot_color(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<Entity<ColorPickerState>> {
        let control = self.slot_color.as_ref()?;
        let (doc, slot, _) = &control.key;
        let focused = self.visible
            && self
                .target
                .as_ref()
                .is_some_and(|t| t.document == *doc && t.object.id == *slot)
            && control.state.read(cx).owns_focus(window, cx);
        focused.then(|| control.state.clone())
    }

    pub(super) fn slot_skin_row(
        &mut self,
        row: &RigRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let dialog = window.has_active_dialog(cx);
        let view = owner.read(cx);
        let (Some(id), Some(doc)) = (view.editor.active_id(), view.editor.document()) else {
            return div().into_any_element();
        };
        let snapshot = doc.skeletal_document();
        let Some(rig) = snapshot.rig() else {
            return div().into_any_element();
        };
        let revision = doc.model_generation();
        let locked = |kind, id: &str| doc.object_state(&ObjectRef::new(kind, id)).locked();
        let row_locked = match row {
            RigRow::MeshSlot(id) => {
                locked(ObjectKind::Mesh, id) || snapshot.attachment_for_mesh(id).is_some()
            }
            RigRow::Placeholder(id) | RigRow::Color(id) | RigRow::Order(id) => {
                locked(ObjectKind::Slot, id)
            }
            RigRow::ReleaseMesh(id) => {
                use zipzi_core::evaluation::EvaluationModel;
                locked(ObjectKind::RigAttachment, id)
                    || snapshot.rig_attachment_is_referenced(rig, id)
                    || snapshot.rig_attachment(id).is_none_or(|a| {
                        locked(ObjectKind::Slot, &a.slot_id) || locked(ObjectKind::Mesh, &a.mesh_id)
                    })
            }
            RigRow::Activation(id) => locked(ObjectKind::Skin, id),
            RigRow::Mapping {
                skin,
                slot,
                placeholder,
            } => {
                locked(ObjectKind::Skin, skin)
                    || locked(ObjectKind::Slot, slot)
                    || locked(ObjectKind::Placeholder, placeholder)
            }
        };
        let disabled = row_locked || view.modal || view.editor.is_busy() || dialog;
        let owner = self.owner.clone();
        if let RigRow::Color(slot) = row {
            let Some(slot) = rig.slots.iter().find(|s| s.id == *slot) else {
                return div().into_any_element();
            };
            let [r, g, b, a] = slot.color;
            let rgba = Rgba { r, g, b, a };
            let slot_id = slot.id.clone();
            let key = (id, slot_id.clone(), revision);
            if self.slot_color.as_ref().is_none_or(|c| c.key != key) {
                let state = cx.new(|cx| ColorPickerState::new(rgba, true, window, cx));
                let subscription =
                    cx.subscribe_in(&state, window, move |panel, source, event, window, cx| {
                        if panel.slot_color.as_ref().is_none_or(|c| &c.state != source)
                            || panel
                                .target
                                .as_ref()
                                .is_none_or(|t| t.document != id || t.object.id != slot_id)
                        {
                            return;
                        }
                        if let ColorPickerEvent::Commit(color) = event {
                            let edit = RigEdit::SetSlotColor {
                                slot: slot_id.clone(),
                                color: [color.r, color.g, color.b, color.a],
                            };
                            let owner = owner.clone();
                            window.defer(cx, move |window, cx| {
                                apply(
                                    &owner,
                                    id,
                                    EditorCommand::EditRig {
                                        edit,
                                        expected_revision: revision,
                                    },
                                    window,
                                    cx,
                                )
                            });
                        }
                    });
                self.slot_color = Some(SlotColorControl {
                    key,
                    state,
                    _subscription: subscription,
                });
            }
            let picker = self.slot_color.as_ref().unwrap().state.clone();
            let label = t!("skeletal.slot_color").into_owned();
            picker.update(cx, |s, cx| {
                s.sync(rgba, label.clone(), disabled, window, cx)
            });
            return div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(label))
                .child(ColorField::new(row.id(), &picker))
                .into_any_element();
        }
        let button = Button::new(SharedString::from(row.id()))
            .small()
            .disabled(disabled);
        if let RigRow::ReleaseMesh(attachment) = row {
            let edit = RigEdit::RemoveMeshAttachment {
                attachment: attachment.clone(),
            };
            return button
                .label(t!("skeletal.release_mesh").into_owned())
                .on_click(move |_, window, cx| {
                    apply(
                        &owner,
                        id,
                        EditorCommand::EditRig {
                            edit: edit.clone(),
                            expected_revision: revision,
                        },
                        window,
                        cx,
                    );
                })
                .into_any_element();
        }
        if let RigRow::Activation(skin) = row {
            let active = rig.setup_skins.contains(skin);
            let mut skins = rig.setup_skins.clone();
            if active {
                skins.retain(|s| s != skin);
            } else {
                skins.push(skin.clone());
            }
            let default_skin = rig.default_skin_id.as_ref() == Some(skin);
            let default_edit = RigEdit::SetDefaultSkin {
                skin: (!default_skin).then(|| skin.clone()),
            };
            let default_owner = owner.clone();
            let choose_default = compact::toggle(
                Button::new(SharedString::from(format!("skin-default-{skin}"))),
                default_skin,
            )
            .disabled(disabled)
            .label(t!("skeletal.default_skin").into_owned())
            .on_click(move |_, window, cx| {
                apply(
                    &default_owner,
                    id,
                    EditorCommand::EditRig {
                        edit: default_edit.clone(),
                        expected_revision: revision,
                    },
                    window,
                    cx,
                );
            });
            let toggle = compact::toggle(button, active)
                .label(t!("skeletal.active_skin").into_owned())
                .on_click(move |_, window, cx| {
                    apply(
                        &owner,
                        id,
                        EditorCommand::SetSetupSkins {
                            skins: skins.clone(),
                            expected_revision: revision,
                        },
                        window,
                        cx,
                    );
                });
            return compact::group(
                "skin-setup",
                t!("skeletal.skin"),
                Axis::Horizontal,
                vec![choose_default, toggle],
            )
            .into_any_element();
        }
        let Some((label, value)) = row.labels(rig) else {
            return div().into_any_element();
        };
        let mapping = matches!(row, RigRow::Mapping { .. });
        let button = if mapping {
            compact::button(button)
                .w_full()
                .min_w_0()
                .justify_start()
                .dropdown_caret(true)
                .tooltip(value.clone())
                .label(value)
        } else {
            button.label(value)
        };
        let row = row.clone();
        let menu = button.dropdown_menu(move |menu, _, _| {
            let mut menu = if mapping { compact::menu(menu) } else { menu };
            for (name, checked, edit) in row.choices(&snapshot) {
                let owner = owner.clone();
                menu = menu.item(PopupMenuItem::new(name).checked(checked).on_click(
                    move |_, window, cx| {
                        apply(
                            &owner,
                            id,
                            EditorCommand::EditRig {
                                edit: edit.clone(),
                                expected_revision: revision,
                            },
                            window,
                            cx,
                        );
                    },
                ));
            }
            menu
        });
        if mapping {
            compact::inline_property_row(label, menu, cx).into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().truncate().child(label))
                .child(menu)
                .into_any_element()
        }
    }
}
