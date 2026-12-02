//! Constraint references use the same compact rows in the creation draft and inspector.
use super::*;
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
    Target,
}
impl Reference {
    fn kind(self, c: &RigConstraint) -> ObjectKind {
        if self == Self::Target && matches!(c.kind, ConstraintKind::Path { .. }) {
            ObjectKind::Slot
        } else {
            ObjectKind::Bone
        }
    }
    fn id(self, c: &RigConstraint) -> Option<&str> {
        match self {
            Self::Bone(i) => c.bones.get(i).map(String::as_str),
            Self::Target => (!c.target.is_empty()).then_some(c.target.as_str()),
        }
    }
    pub(crate) fn key(self) -> String {
        match self {
            Self::Bone(i) => format!("constraint-bone-{i}"),
            Self::Target => "constraint-target".into(),
        }
    }
    fn label(self, c: &RigConstraint) -> SharedString {
        match self {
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
    AddMapping,
    RemoveMapping(usize),
}

impl Change {
    fn apply(self, d: &mut ConstraintDraft, doc: &Document) -> anyhow::Result<()> {
        match self {
            Self::Set(Reference::Target, id) => {
                if id != d.record.target {
                    d.path_edits.clear();
                    d.new_slot = None;
                }
                d.control = None;
                d.record.target = id;
            }
            Self::Set(Reference::Bone(i), id) if i == d.record.bones.len() => {
                d.record.bones.push(id)
            }
            Self::Set(Reference::Bone(i), id) => d.record.bones[i] = id,
            Self::Add(id) => d.record.bones.push(id),
            Self::Remove(i) => {
                d.record.bones.remove(i);
            }
            Self::Move(from, to) => {
                let b = d.record.bones.remove(from);
                d.record.bones.insert(to, b);
            }
            Self::AddMapping => {
                if let ConstraintKind::Transform { mappings, .. } = &mut d.record.kind {
                    mappings.push(super::mapping::mapping(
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
        if d.record.bones.is_empty() {
            d.preview = None;
            d.step = Step::Bones;
            return Ok(());
        }
        d.prepare(doc)
    }
}

/// A menu or popup may outlive its row after Undo, a draft pick, or a tab switch.
#[derive(Clone)]
pub(crate) struct FieldTarget {
    context: AuthoringContext,
    record: RigConstraint,
    draft: bool,
}
impl FieldTarget {
    pub(crate) fn new(context: AuthoringContext, record: &RigConstraint, draft: bool) -> Self {
        Self {
            context,
            record: record.clone(),
            draft,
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
        if self.draft {
            if view.constraint_draft().is_some_and(|d| {
                d.record.id == self.record.id
                    && d.record.bones == self.record.bones
                    && d.record.target == self.record.target
            }) {
                let keep_picking = view.constraint_draft().unwrap().step == Step::Bones
                    && !matches!(change, Change::Set(Reference::Target, _));
                view.update_constraint(cx, |d, doc| {
                    change.apply(d, doc)?;
                    if keep_picking {
                        d.step = Step::Bones;
                        d.preview = None;
                    }
                    Ok(())
                });
            }
            return;
        }
        if view.constraint_draft().is_some()
            || !view.prepare_property_inputs(self.context.editing.document, w, cx)
        {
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
        let ids = if kind == ObjectKind::Slot {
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
                ancestor = bone.parent_id.as_deref().and_then(|id| model.bone(id));
            }
        }
        ids.iter()
            .filter_map(|id| {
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
                            ancestor = model.bone(at)?.parent_id.as_deref();
                        }
                    } else if let Reference::Bone(i) = field
                        && let Some(other) = c
                            .bones
                            .iter()
                            .enumerate()
                            .find(|(n, _)| *n != i)
                            .map(|(_, b)| b)
                        && model.bone(id)?.parent_id.as_ref() != Some(other)
                        && model.bone(other)?.parent_id.as_ref() != Some(id)
                    {
                        return None;
                    }
                }
                Some(Choice {
                    value: id.clone(),
                    label: index.name(&object).to_owned().into(),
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
    provisional: Option<String>,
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
        "{}-{:?}-{}-{:?}-{}-{}-{}-{}-{value}",
        c.id,
        target.context.editing,
        target.context.revision,
        c.bones,
        c.target,
        target.draft,
        &*rust_i18n::locale(),
        key
    ));
    let state = window.use_keyed_state(identity, cx, |window, cx| {
        let mut choices = target.choices(doc, field);
        if let Some(text) = &provisional {
            choices.push(Choice {
                value: value.into(),
                label: text.clone().into(),
            });
        }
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
    let select = compact::property_select(
        Select::new(&state)
            .id(SharedString::from(key.clone()))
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
    let object = ObjectRef::new(field.kind(c), value);
    if !value.is_empty() && provisional.is_none() {
        let context = target.context;
        let w = owner.clone();
        body = body.child(
            icon(
                format!("{key}-locate"),
                IconName::Focus,
                t!("skeletal.locate_reference").into(),
            )
            .on_click(move |_, window, cx| {
                _ = w.update(cx, |v, cx| {
                    if AuthoringContext::capture(&v.editor) == Some(context) {
                        let Some(dock) = &v.dock else { return };
                        let tree = dock.bone_tree.clone();
                        let object = object.clone();
                        let owner = cx.weak_entity();
                        dock.show(PanelKind::BoneTree, None, window, cx);
                        window.defer(cx, move |window, cx| {
                            if owner.upgrade().is_some_and(|v| {
                                AuthoringContext::capture(&v.read(cx).editor) == Some(context)
                            }) {
                                tree.update(cx, |p, cx| {
                                    p.locate_object(
                                        context.editing.document,
                                        object,
                                        crate::panels::RevealKind::Located,
                                        window,
                                        cx,
                                    )
                                });
                            }
                        });
                    }
                });
            }),
        );
    }
    if target.draft
        && !c.bones.is_empty()
        && (field == Reference::Target || field == Reference::Bone(0))
    {
        let id = c.id.clone();
        let w = owner.clone();
        let tip = t!(if field == Reference::Target {
            "skeletal.change_target"
        } else {
            "skeletal.change_bones"
        });
        body = body.child(
            icon(format!("{key}-pick"), IconName::MousePointer, tip.into()).on_click(
                move |_, _, cx| {
                    _ = w.update(cx, |v, cx| {
                        if v.constraint_draft().is_some_and(|d| d.id() == id) {
                            v.update_constraint(cx, |d, _| {
                                if field == Reference::Target {
                                    d.step = Step::Target;
                                } else {
                                    d.prior_bones = Some(d.record.bones.clone());
                                    d.step = Step::Bones;
                                }
                                d.preview = None;
                                Ok(())
                            });
                        }
                    });
                },
            ),
        );
    }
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
            body = body.child(
                icon(
                    format!("{key}-add"),
                    IconName::Plus,
                    t!("skeletal.add_driven").into(),
                )
                .disabled(disabled)
                .dropdown_menu(move |mut menu, _, cx| {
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
        if count > 1 {
            let t = target.clone();
            let w = owner.clone();
            body = body.child(
                icon(
                    format!("{key}-remove"),
                    IconName::X,
                    t!("skeletal.remove_driven").into(),
                )
                .disabled(disabled)
                .on_click(move |_, win, cx| {
                    _ = w.update(cx, |v, cx| t.change(v, Change::Remove(i), win, cx));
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

pub(crate) fn mapping_actions(
    target: FieldTarget,
    owner: WeakEntity<EditorView>,
    disabled: bool,
    cx: &App,
) -> AnyElement {
    let ConstraintKind::Transform { mappings, .. } = &target.record.kind else {
        return div().into_any_element();
    };
    let add = target.clone();
    let w = owner.clone();
    let mut buttons = div().flex().items_center().child(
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
