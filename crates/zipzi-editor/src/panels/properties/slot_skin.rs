use super::*;
use crate::ui::color_picker::{ColorField, ColorPickerEvent, ColorPickerState};
use crate::{authoring::AuthoringContext, properties::Choice, ui::object_reference};
use gpui_kit::component::{
    IndexPath,
    select::{SearchableVec, Select, SelectEvent, SelectState},
};
use zipzi_core::skeleton::Skeleton;
use zipzi_core::state::DocumentState;
use zipzi_editor_core::{EditorCommand, ObjectKind};
use zipzi_sdk::{RigEdit, SkinMappingTarget};

pub(super) const OTHER_PLACEHOLDERS: &str = "skin-other-placeholders";

#[derive(Clone, PartialEq, Eq)]
pub(super) enum RigRow {
    Color(String),
    DarkColor(String),
    Activation(String),
    Mapping {
        skin: String,
        slot: String,
        placeholder: String,
    },
}

impl RigRow {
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
            Self::Color(id) => format!("slot-color-{id}"),
            Self::DarkColor(id) => format!("slot-dark-color-{id}"),
            Self::Activation(id) => format!("skin-activate-{id}"),
            Self::Mapping {
                skin, placeholder, ..
            } => format!("skin-map-{skin}-{placeholder}"),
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

fn apply_timeline(
    owner: &WeakEntity<EditorView>,
    doc: DocumentId,
    command: zipzi_editor_core::TimelineCommand,
    window: &mut Window,
    cx: &mut App,
) {
    let _ = owner.update(cx, |v, cx| {
        if v.editor.active_id() == Some(doc) && v.prepare_property_inputs(doc, window, cx) {
            let result = v.editor.execute_timeline(doc, command);
            v.complete_edit(result, cx);
        }
    });
}

pub(super) struct SlotColorControl {
    key: (DocumentId, String, u64, bool),
    state: Entity<ColorPickerState>,
    _subscription: Subscription,
}

impl PropertiesPanel {
    pub(super) fn focused_slot_color(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<Entity<ColorPickerState>> {
        [self.slot_color.as_ref(), self.slot_dark_color.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|control| {
                let (doc, slot, _, _) = &control.key;
                let focused = self.visible
                    && self
                        .target
                        .as_ref()
                        .is_some_and(|t| t.document == *doc && t.object.id == *slot)
                    && control.state.read(cx).owns_focus(window, cx);
                focused.then(|| control.state.clone())
            })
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
        let revision = doc.model_generation();
        let locked = |kind, id: &str| doc.object_state(&ObjectRef::new(kind, id)).locked();
        let row_locked = match row {
            RigRow::Color(id) | RigRow::DarkColor(id) => locked(ObjectKind::Slot, id),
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
        let context = AuthoringContext::capture(&view.editor);
        let is_animation =
            view.editor.editing_context() == Some(zipzi_editor_core::EditingContext::Animation);
        let disabled = if is_animation {
            !view.editor.motion_head_editable()
                || row_locked
                || view.modal
                || view.editor.is_busy()
                || dialog
        } else {
            context.is_none() || row_locked || view.modal || view.editor.is_busy() || dialog
        };
        let owner = self.owner.clone();
        if let RigRow::Color(slot) = row {
            let Some(slot) = snapshot.slot(slot) else {
                return div().into_any_element();
            };
            let [r, g, b, a] = if is_animation {
                view.editor
                    .motion_slot_color(&slot.id)
                    .unwrap_or(slot.color)
            } else {
                slot.color
            };
            let rgba = Rgba { r, g, b, a };
            let slot_id = slot.id.clone();
            let key = (id, slot_id.clone(), revision, is_animation);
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
                            let rgba = [color.r, color.g, color.b, color.a];
                            let slot_id = slot_id.clone();
                            let owner = owner.clone();
                            window.defer(cx, move |window, cx| {
                                if is_animation {
                                    apply_timeline(
                                        &owner,
                                        id,
                                        zipzi_editor_core::TimelineCommand::WriteSlotColor {
                                            slot: slot_id,
                                            color: rgba,
                                        },
                                        window,
                                        cx,
                                    );
                                } else {
                                    apply(
                                        &owner,
                                        id,
                                        EditorCommand::EditRig {
                                            edit: RigEdit::SetSlotColor {
                                                slot: slot_id,
                                                color: rgba,
                                            },
                                            expected_revision: revision,
                                        },
                                        window,
                                        cx,
                                    );
                                }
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
            return compact::inline_property_row(label, ColorField::new(row.id(), &picker), cx)
                .into_any_element();
        }
        if let RigRow::DarkColor(slot) = row {
            let Some(slot) = snapshot.slot(slot) else {
                return div().into_any_element();
            };
            let [r, g, b] = if is_animation {
                view.editor
                    .motion_slot_dark_color(&slot.id)
                    .unwrap_or_else(|| slot.dark_color.unwrap_or([0.; 3]))
            } else {
                slot.dark_color.unwrap_or([0.; 3])
            };
            let rgba = Rgba { r, g, b, a: 1.0 };
            let slot_id = slot.id.clone();
            let key = (id, slot_id.clone(), revision, is_animation);
            if self.slot_dark_color.as_ref().is_none_or(|c| c.key != key) {
                let state = cx.new(|cx| ColorPickerState::new(rgba, false, window, cx));
                let subscription =
                    cx.subscribe_in(&state, window, move |panel, source, event, window, cx| {
                        if panel
                            .slot_dark_color
                            .as_ref()
                            .is_none_or(|c| &c.state != source)
                            || panel
                                .target
                                .as_ref()
                                .is_none_or(|t| t.document != id || t.object.id != slot_id)
                        {
                            return;
                        }
                        if let ColorPickerEvent::Commit(color) = event {
                            let rgb = [color.r, color.g, color.b];
                            let slot_id = slot_id.clone();
                            let owner = owner.clone();
                            window.defer(cx, move |window, cx| {
                                if is_animation {
                                    apply_timeline(
                                        &owner,
                                        id,
                                        zipzi_editor_core::TimelineCommand::WriteSlotDarkColor {
                                            slot: slot_id,
                                            color: rgb,
                                        },
                                        window,
                                        cx,
                                    );
                                } else {
                                    apply(
                                        &owner,
                                        id,
                                        EditorCommand::EditRig {
                                            edit: RigEdit::SetSlotDarkColor {
                                                slot: slot_id,
                                                color: (rgb != [0.; 3]).then_some(rgb),
                                            },
                                            expected_revision: revision,
                                        },
                                        window,
                                        cx,
                                    );
                                }
                            });
                        }
                    });
                self.slot_dark_color = Some(SlotColorControl {
                    key,
                    state,
                    _subscription: subscription,
                });
            }
            let picker = self.slot_dark_color.as_ref().unwrap().state.clone();
            let label = t!("skeletal.slot_dark_color").into_owned();
            picker.update(cx, |s, cx| {
                s.sync(rgba, label.clone(), disabled, window, cx)
            });
            return compact::inline_property_row(label, ColorField::new(row.id(), &picker), cx)
                .into_any_element();
        }
        let Some(rig) = snapshot.rig() else {
            return div().into_any_element();
        };
        let button = Button::new(SharedString::from(row.id()))
            .small()
            .disabled(disabled);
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
        let RigRow::Mapping {
            skin,
            slot,
            placeholder,
        } = row
        else {
            unreachable!()
        };
        let Some(record) = snapshot.slot(slot) else {
            return Empty.into_any_element();
        };
        let Some(p) = record.placeholders.iter().find(|p| p.id == *placeholder) else {
            return Empty.into_any_element();
        };
        let label = format!("{} / {}", record.name, p.name);
        let current = snapshot
            .skin(skin)
            .and_then(|s| s.entries.iter().find(|e| e.placeholder_id == *placeholder))
            .map(|e| e.target_id.clone())
            .unwrap_or_default();
        let object = snapshot.slot_member(&current).map(|(_, m)| {
            ObjectRef::new(
                if m.mesh_id().is_some() {
                    ObjectKind::Mesh
                } else {
                    ObjectKind::ControlShape
                },
                &current,
            )
        });
        let key = row.id();
        let state_key = format!("{key}-{id:?}-{revision}-{}", &*rust_i18n::locale());
        let state = window.use_keyed_state(SharedString::from(state_key), cx, |window, cx| {
            let choices: Vec<_> = std::iter::once(Choice {
                label: mapping_default(rig, skin).into(),
                value: String::new(),
            })
            .chain(
                zipzi_editor_core::Document::slot_skin_mapping_targets(&snapshot, slot)
                    .into_iter()
                    .map(|(value, label)| Choice {
                        value,
                        label: label.into(),
                    }),
            )
            .collect();

            let slot = slot.clone();
            let skin = skin.clone();
            let placeholder = placeholder.clone();
            let controls: std::collections::HashSet<_> = record
                .members
                .iter()
                .filter(|m| m.control().is_some())
                .map(|m| m.target_id().to_owned())
                .collect();
            let selected = choices
                .iter()
                .position(|c| c.value == current)
                .map(IndexPath::new);
            let state = cx.new(|cx| {
                SelectState::new(SearchableVec::new(choices), selected, window, cx).searchable(true)
            });
            let owner = owner.clone();
            let sub = cx.subscribe_in(
                &state,
                window,
                move |_, _, event: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        let target = (!value.is_empty()).then(|| {
                            if controls.contains(value) {
                                SkinMappingTarget::Control(value.clone())
                            } else {
                                SkinMappingTarget::Mesh(value.clone())
                            }
                        });
                        let edit = RigEdit::SetSkinMapping {
                            skin: skin.clone(),
                            slot: slot.clone(),
                            placeholder: placeholder.clone(),
                            target,
                            enable_mesh: false,
                        };
                        apply(
                            &owner,
                            id,
                            EditorCommand::EditRig {
                                edit,
                                expected_revision: revision,
                            },
                            window,
                            cx,
                        );
                    }
                },
            );
            (state, sub)
        });
        let clear = RigEdit::SetSkinMapping {
            skin: skin.clone(),
            slot: slot.clone(),
            placeholder: placeholder.clone(),
            target: None,
            enable_mesh: false,
        };
        let state = state.read(cx).0.clone();
        if state.read(cx).selected_value() != Some(&current) {
            state.update(cx, |s, cx| s.set_selected_value(&current, window, cx));
        }
        let select = Select::new(&state)
            .id(SharedString::from(key.clone()))
            .accessibility_label(label.clone())
            .disabled(disabled)
            .when_some(object, |select, object| {
                let kind = object.kind;
                select
                    .prefix(move || object_reference::prefix(kind))
                    .suffix(move || {
                        let locate = context.map(|context| {
                            object_reference::locate_button(
                                &key,
                                owner.clone(),
                                context,
                                object.clone(),
                            )
                        });
                        let w = owner.clone();
                        let edit = clear.clone();
                        let remove = object_reference::clear_button(&key, disabled).on_click(
                            move |_, win, cx| {
                                cx.stop_propagation();
                                apply(
                                    &w,
                                    id,
                                    EditorCommand::EditRig {
                                        edit: edit.clone(),
                                        expected_revision: revision,
                                    },
                                    win,
                                    cx,
                                );
                            },
                        );
                        object_reference::suffix(locate, Some(remove))
                    })
            });
        compact::inline_property_row(label, compact::property_select(select), cx).into_any_element()
    }
}
