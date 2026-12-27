//! Inline constraint reference and mapping fields for Properties.
use super::*;
use crate::ui::object_reference;
use crate::{properties::Choice, ui::compact};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable, IndexPath,
        button::{Button, ButtonVariants},
        menu::DropdownMenu,
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
};
use zipzi_editor_core::Document;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Reference {
    Bone(usize),
    Driver,
    Target,
}
impl Reference {
    fn kind(self, c: &RigConstraint) -> ObjectKind {
        if self == Self::Target && matches!(c.kind, ConstraintKind::Slider { .. }) {
            ObjectKind::Motion
        } else if self == Self::Target && matches!(c.kind, ConstraintKind::Path { .. }) {
            ObjectKind::Slot
        } else {
            ObjectKind::Bone
        }
    }
    fn id(self, c: &RigConstraint) -> Option<&str> {
        match self {
            Self::Driver => match &c.kind {
                ConstraintKind::Slider {
                    source: SliderSource::Bone { bone, .. },
                    ..
                } => Some(bone.as_str()),
                _ => None,
            },
            Self::Bone(i) => c.bones.get(i).map(String::as_str),
            Self::Target => (!c.target.is_empty()).then_some(c.target.as_str()),
        }
    }
    pub(crate) fn key(self) -> String {
        match self {
            Self::Bone(i) => format!("constraint-bone-{i}"),
            Self::Driver => "slider-driver".into(),
            Self::Target => "constraint-target".into(),
        }
    }
    fn label(self, c: &RigConstraint) -> SharedString {
        match self {
            Self::Driver => t!("skeletal.source_bone").into(),
            Self::Bone(i) if c.bones.len() > 1 => {
                format!("{} {}", t!("skeletal.driven_bones"), i + 1).into()
            }
            Self::Bone(_) => t!("skeletal.driven_bones").into(),
            Self::Target if matches!(c.kind, ConstraintKind::Transform { .. }) => {
                t!("skeletal.source_bone").into()
            }
            Self::Target if matches!(c.kind, ConstraintKind::Path { .. }) => {
                t!("skeletal.slot").into()
            }
            Self::Target => t!("skeletal.constraint_target").into(),
        }
    }
}

#[derive(Clone)]
enum Change {
    Set(Reference, String),
    Add(String),
    Remove(usize),
    Move(usize, usize),
    Preset(&'static [TransformProperty]),
    AddMapping,
    RemoveMapping(usize),
}

impl Change {
    fn apply(self, d: &mut ConstraintDraft, doc: &Document) -> anyhow::Result<()> {
        match self {
            Self::Set(Reference::Driver, id) => {
                let ConstraintKind::Slider {
                    source: SliderSource::Bone { bone, .. },
                    ..
                } = &mut d.record.kind
                else {
                    anyhow::bail!("Missing Slider driver")
                };
                *bone = id;
            }
            Self::Set(Reference::Target, id) => d.record.target = id,
            Self::Set(Reference::Bone(i), id) => d.record.bones[i] = id,
            Self::Add(id) => d.record.bones.push(id),
            Self::Remove(i) => {
                d.record.bones.remove(i);
            }
            Self::Move(from, to) => {
                let b = d.record.bones.remove(from);
                d.record.bones.insert(to, b);
            }
            Self::Preset(keys) => {
                if let ConstraintKind::Transform { mappings, .. } = &mut d.record.kind {
                    *mappings = keys.iter().map(|k| mapping(*k, *k)).collect();
                }
            }
            Self::AddMapping => {
                if let ConstraintKind::Transform { mappings, .. } = &mut d.record.kind {
                    mappings.push(mapping(
                        TransformProperty::Rotate,
                        TransformProperty::Rotate,
                    ));
                }
            }
            Self::RemoveMapping(i) => {
                if let ConstraintKind::Transform { mappings, .. } = &mut d.record.kind {
                    mappings.remove(i);
                }
            }
        }
        d.prepare(doc)
    }
}

/// A menu or popup may outlive its row after Undo, a draft pick, or a tab switch.
#[derive(Clone)]
pub(crate) struct FieldTarget {
    context: AuthoringContext,
    record: RigConstraint,
}
impl FieldTarget {
    pub(crate) fn new(context: AuthoringContext, record: &RigConstraint) -> Self {
        Self {
            context,
            record: record.clone(),
        }
    }
    fn change(
        &self,
        view: &mut EditorView,
        change: Change,
        w: &mut Window,
        cx: &mut Context<EditorView>,
    ) {
        if AuthoringContext::capture(&view.editor) != Some(self.context) || view.editor.is_busy() {
            return;
        }
        if !view.prepare_property_inputs(self.context.editing.document, w, cx) {
            return;
        }
        let doc = view.editor.document().unwrap();
        if doc.skeletal_document().skeletal_constraint(&self.record.id) != Some(&self.record)
            || doc
                .object_state(&ObjectRef::new(ObjectKind::RigConstraint, &self.record.id))
                .locked()
        {
            return;
        }
        let mut edit =
            ConstraintDraft::existing(self.context, self.record.clone(), doc.preview_revision());
        match change.apply(&mut edit, doc) {
            Ok(()) => {
                if let Some(plan) = edit.preview {
                    view.publish_constraint_change(self.context, &plan, w, cx);
                }
            }
            Err(err) => view.set_edit_error(err.to_string(), cx),
        }
    }
    fn choices(&self, doc: &Document, field: Reference) -> Vec<Choice> {
        let model = doc.skeletal_document();
        let c = &self.record;
        let kind = field.kind(c);
        let ids = if kind == ObjectKind::Motion {
            model.motion_order()
        } else if kind == ObjectKind::Slot {
            model.slot_order()
        } else {
            model.bone_order()
        };
        let states = doc.object_state_index();
        let index = doc.object_index();
        let mut target_ancestors = std::collections::HashSet::new();
        if matches!(field, Reference::Bone(_)) && matches!(c.kind, ConstraintKind::Ik { .. }) {
            let mut ancestor = model.bone(&c.target);
            while let Some(bone) = ancestor {
                target_ancestors.insert(bone.id.as_str());
                ancestor = bone.parent_bone().and_then(|id| model.bone(id));
            }
        }
        ids.iter()
            .filter_map(|id| {
                if kind == ObjectKind::Bone && !model.is_solver_bone(id) {
                    return None;
                }
                let object = ObjectRef::new(kind, id);
                let current = field.id(c) == Some(id.as_str());
                if !current && (states.is_locked(&object) || target_ancestors.contains(id.as_str()))
                {
                    return None;
                }
                if matches!(field, Reference::Bone(_)) && !current && c.bones.contains(id) {
                    return None;
                }
                if matches!(c.kind, ConstraintKind::Ik { .. }) && !current {
                    if field == Reference::Target {
                        let mut ancestor = Some(id.as_str());
                        while let Some(at) = ancestor {
                            if c.bones.iter().any(|b| b == at) {
                                return None;
                            }
                            ancestor = model.bone(at)?.parent_bone();
                        }
                    } else if let Reference::Bone(i) = field
                        && let Some(other) = c
                            .bones
                            .iter()
                            .enumerate()
                            .find(|(n, _)| *n != i)
                            .map(|(_, b)| b)
                        && model.bone(id)?.parent_bone() != Some(other.as_str())
                        && model.bone(other)?.parent_bone() != Some(id.as_str())
                    {
                        return None;
                    }
                }
                Some(Choice {
                    value: id.clone(),
                    label: if kind == ObjectKind::Motion {
                        model.motion(id)?.name.clone().into()
                    } else {
                        index.name(&object).to_owned().into()
                    },
                })
            })
            .collect()
    }
}

fn icon(id: String, kind: IconName, label: SharedString) -> Button {
    compact::button(Button::new(SharedString::from(id)))
        .ghost()
        .icon(kind)
        .tooltip(label.clone())
        .accessibility_label(label)
}

pub(crate) fn reference_row(
    field: Reference,
    target: &FieldTarget,
    doc: &Document,
    owner: WeakEntity<EditorView>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let c = &target.record;
    let key = field.key();
    let value = field.id(c).unwrap_or_default();
    let label = field.label(c);
    let target_copy = target.clone();
    let w = owner.clone();
    // Virtual rows keep the searchable list through repaints. Recreate it when its choices or owner change.
    let identity = SharedString::from(format!(
        "{}-{:?}-{}-{:?}-{}-{}-{}-{value}",
        c.id,
        target.context.editing,
        target.context.revision,
        c.bones,
        c.target,
        &*rust_i18n::locale(),
        key
    ));
    let state = window.use_keyed_state(identity, cx, |window, cx| {
        let choices = target.choices(doc, field);
        let selected = choices
            .iter()
            .position(|v| v.value == value)
            .map(IndexPath::new);
        let state = cx.new(|cx| {
            SelectState::new(SearchableVec::new(choices), selected, window, cx).searchable(true)
        });
        let sub = cx.subscribe_in(
            &state,
            window,
            move |_, _, e: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                if let SelectEvent::Confirm(Some(v)) = e
                    && field.id(&target_copy.record) != Some(v)
                {
                    _ = w.update(cx, |view, cx| {
                        target_copy.change(view, Change::Set(field, v.clone()), window, cx)
                    });
                }
            },
        );
        (state, sub)
    });
    let state = state.read(cx).0.clone();
    if state.read(cx).selected_value().map(String::as_str) != Some(value) && !value.is_empty() {
        state.update(cx, |s, cx| {
            s.set_selected_value(&value.to_string(), window, cx)
        });
    }
    let ref_owner = owner.clone();
    let ref_target = target.clone();
    let ref_key = key.clone();
    let kind = field.kind(c);
    let object = ObjectRef::new(kind, value);
    let select = compact::property_select(
        Select::new(&state)
            .id(SharedString::from(key.clone()))
            .prefix(move || object_reference::prefix(kind))
            .when(!value.is_empty(), |select| {
                select.suffix(move || {
                    let locate = object_reference::locate_button(
                        &ref_key,
                        ref_owner.clone(),
                        ref_target.context,
                        object.clone(),
                    );
                    let clear = if let Reference::Bone(i) = field
                        && ref_target.record.bones.len() > 1
                    {
                        let w = ref_owner.clone();
                        let t = ref_target.clone();
                        Some(object_reference::clear_button(&ref_key, disabled).on_click(
                            move |_, win, cx| {
                                cx.stop_propagation();
                                _ = w.update(cx, |v, cx| t.change(v, Change::Remove(i), win, cx));
                            },
                        ))
                    } else {
                        None
                    };
                    object_reference::suffix(Some(locate), clear)
                })
            })
            .placeholder(t!("skeletal.choose_reference"))
            .accessibility_label(label.clone())
            .disabled(disabled),
    );
    let mut body = div()
        .w_full()
        .flex()
        .items_center()
        .min_w_0()
        .gap(compact::rem(compact::GAP))
        .child(div().flex_1().min_w_0().child(select));
    if let Reference::Bone(i) = field {
        let count = c.bones.len();
        let many = matches!(
            c.kind,
            ConstraintKind::Transform { .. } | ConstraintKind::Path { .. }
        );
        if count > 0
            && i + 1 == count
            && (many || (matches!(c.kind, ConstraintKind::Ik { .. }) && count < 2))
        {
            let t = target.clone();
            let w = owner.clone();
            let label = t!("skeletal.add_driven");
            body = body.child(
                compact::field_action(Button::new(SharedString::from(format!("{key}-add"))))
                    .icon(IconName::Plus)
                    .tooltip(label.clone())
                    .accessibility_label(label)
                    .disabled(disabled)
                    .dropdown_menu(move |menu, _, cx| {
                        let mut menu = compact::menu(menu).scrollable(true);
                        let Some(view) = w.upgrade() else { return menu };
                        let view = view.read(cx);
                        let Some(doc) = view.editor.document() else {
                            return menu;
                        };
                        for choice in t.choices(doc, Reference::Bone(count)) {
                            let t = t.clone();
                            let w = w.clone();
                            menu = menu.item(PopupMenuItem::new(choice.label).on_click(
                                move |_, window, cx| {
                                    _ = w.update(cx, |v, cx| {
                                        t.change(v, Change::Add(choice.value.clone()), window, cx)
                                    });
                                },
                            ));
                        }
                        menu
                    }),
            );
        }
        if many && count > 1 {
            let t = target.clone();
            return compact::property_row(label, body, cx)
                .id(SharedString::from(format!("{key}-row")))
                .test_support()
                .on_drag(
                    BoneRow {
                        constraint: c.id.clone(),
                        id: c.bones[i].clone(),
                        label: doc
                            .object_index()
                            .name(&ObjectRef::new(ObjectKind::Bone, &c.bones[i]))
                            .to_owned(),
                    },
                    |r, _, _, cx| cx.new(|_| r.clone()),
                )
                .on_drop(move |r: &BoneRow, window, cx| {
                    if !disabled
                        && r.constraint == t.record.id
                        && let Some(from) = t.record.bones.iter().position(|b| b == &r.id)
                        && from != i
                    {
                        _ = owner
                            .update(cx, |v, cx| t.change(v, Change::Move(from, i), window, cx));
                    }
                })
                .into_any_element();
        }
    }
    compact::property_row(label, body, cx).into_any_element()
}
#[derive(Clone)]
struct BoneRow {
    constraint: String,
    id: String,
    label: String,
}
impl Render for BoneRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(self.label.clone())
    }
}

pub(super) fn mapping(from: TransformProperty, to: TransformProperty) -> TransformMapping {
    TransformMapping {
        from,
        to,
        origin: 0.,
        offset: 0.,
        scale: 1.,
        max: 100.,
    }
}
pub(crate) fn mapping_actions(
    target: FieldTarget,
    owner: WeakEntity<EditorView>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let ConstraintKind::Transform { mappings, .. } = &target.record.kind else {
        return div().into_any_element();
    };
    let presets = [
        ("skeletal.follow_rotation", &[TransformProperty::Rotate][..]),
        (
            "skeletal.follow_position",
            &[TransformProperty::X, TransformProperty::Y][..],
        ),
    ];
    let label = presets
        .iter()
        .find(|(_, keys)| {
            mappings.len() == keys.len()
                && mappings
                    .iter()
                    .zip(keys.iter())
                    .all(|(m, k)| m == &mapping(*k, *k))
        })
        .map_or("skeletal.custom_mapping", |(key, _)| *key);
    let preset_target = target.clone();
    let preset_owner = owner.clone();
    let preset = compact::button(Button::new("constraint-mapping-preset"))
        .label(t!(label))
        .disabled(disabled)
        .dropdown_menu(move |mut menu, _, _| {
            for (key, keys) in presets {
                let t = preset_target.clone();
                let w = preset_owner.clone();
                menu = menu.item(PopupMenuItem::new(t!(key)).checked(label == key).on_click(
                    move |_, win, cx| {
                        _ = w.update(cx, |v, cx| t.change(v, Change::Preset(keys), win, cx));
                    },
                ));
            }
            menu
        });
    let add = target.clone();
    let w = owner.clone();
    let mut buttons = div().flex().items_center().child(preset).child(
        icon(
            "constraint-mapping-add".into(),
            IconName::Plus,
            t!("skeletal.add_mapping").into(),
        )
        .disabled(disabled)
        .on_click(move |_, win, cx| {
            _ = w.update(cx, |v, cx| add.change(v, Change::AddMapping, win, cx));
        }),
    );
    if mappings.len() > 1 {
        let labels: Vec<_> = mappings
            .iter()
            .enumerate()
            .map(|(i, m)| format!("{} · {:?} → {:?}", i + 1, m.from, m.to))
            .collect();
        buttons = buttons.child(
            icon(
                "constraint-mapping-remove".into(),
                IconName::Minus,
                t!("skeletal.remove_mapping").into(),
            )
            .disabled(disabled)
            .dropdown_menu(move |mut menu, _, _| {
                for (i, label) in labels.iter().enumerate() {
                    let t = target.clone();
                    let w = owner.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                        move |_, win, cx| {
                            _ = w
                                .update(cx, |v, cx| t.change(v, Change::RemoveMapping(i), win, cx));
                        },
                    ));
                }
                menu
            }),
        );
    }
    compact::property_row(t!("skeletal.mapping_row"), buttons, cx).into_any_element()
}
