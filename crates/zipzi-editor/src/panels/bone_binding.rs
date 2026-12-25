//! Single-object actions shared by the inspector and object menus.
use crate::{EditorView, authoring::AuthoringContext, t, ui::compact};
use gpui_kit::{
    component::{
        Disableable, Sizable,
        button::Button,
        menu::{PopupMenu, PopupMenuItem},
    },
    prelude::*,
    *,
};
use zipzi_core::SpaceParentId;
use zipzi_editor_core::{
    EditTarget, Editor, EditorCommand as C, ObjectKind as K, ObjectRef, ToolId,
};

enum Intent {
    Follow,
    Skin,
    Edit,
}
struct Action {
    object: ObjectRef,
    context: AuthoringContext,
    label: String,
    hint: String,
    id: &'static str,
    command: Intent,
    enabled: bool,
}
struct Controls {
    name: String,
    status: String,
    actions: Vec<Action>,
}
fn controls(e: &Editor, o: &ObjectRef) -> Option<Controls> {
    if !matches!(o.kind, K::Mesh | K::Deformer) {
        return None;
    }
    let context = AuthoringContext::capture(e)?;
    let doc = e.document()?;
    let m = doc.skeletal_document();
    let mesh = o.kind == K::Mesh;
    let (name, parent) = if mesh {
        let a = m.mesh(&o.id)?;
        (&a.name, &a.parent_id)
    } else {
        let a = m.transform(&o.id)?;
        a.warp()?;
        (&a.name, &a.parent_id)
    };
    let mut parts = vec![
        t!(if mesh {
            "editor.bone_single"
        } else {
            "editor.bone_group"
        })
        .into_owned(),
    ];
    let mut actions = Vec::new();
    let setup = e.edit_target() == EditTarget::Setup
        && e.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling);
    let mut add = |target: &ObjectRef, id, label: String, command, enabled: bool| {
        actions.push(Action {
            object: target.clone(),
            context,
            label,
            id,
            hint: match command {
                Intent::Follow if !enabled => t!("editor.bone_follow_unavailable").into_owned(),
                Intent::Follow => t!("editor.bone_follow_hint").into_owned(),
                Intent::Skin if mesh => t!("editor.bone_mesh_hint").into_owned(),
                Intent::Skin => t!("editor.bone_group_hint").into_owned(),
                Intent::Edit => t!("editor.bone_edit").into_owned(),
            },
            command,
            enabled: enabled
                && setup
                && !e.picking_weight_bones()
                && !doc.object_state(target).locked(),
        })
    };
    let skin = m.geometry_skinning(&o.id);
    let follow = matches!(parent, Some(SpaceParentId::Bone(_)));
    if let Some(skin) = skin {
        parts.push(t!("editor.bone_skinned", count = skin.referenced_bones().len()).into_owned());
        add(
            o,
            "binding-edit",
            t!("editor.bone_edit").into_owned(),
            Intent::Edit,
            true,
        );
    } else if let Some(SpaceParentId::Bone(id)) = parent {
        parts.push(t!("editor.bone_followed", name = m.bone(id)?.name.clone()).into_owned());
    }
    let mut inherited = false;
    let mut ancestor = parent;
    while let Some(SpaceParentId::Transform(id)) = ancestor {
        let a = m.transform(id)?;
        if a.warp_skinning.is_some() || matches!(a.parent_id, Some(SpaceParentId::Bone(_))) {
            inherited = true;
            if let Some(SpaceParentId::Bone(bone)) = &a.parent_id {
                parts.push(
                    t!(
                        "editor.bone_parent_follow",
                        name = a.name.clone(),
                        bone = m.bone(bone)?.name.clone()
                    )
                    .into_owned(),
                );
            } else {
                parts.push(t!("editor.bone_inherit", name = a.name.clone()).into_owned());
            }
            if skin.is_none() && a.warp_skinning.is_some() {
                add(
                    &ObjectRef::new(K::Deformer, id),
                    "binding-parent",
                    format!("{} · {}", a.name, t!("editor.bone_edit")),
                    Intent::Edit,
                    true,
                );
            }
            break;
        }
        ancestor = &a.parent_id;
    }
    if !setup {
        parts.push(t!("editor.tool_setup_required").into_owned())
    } else if m.bone_order().is_empty() {
        parts.push(t!("editor.bone_no_bones").into_owned())
    } else if skin.is_none() {
        add(
            o,
            "binding-follow",
            t!(if follow {
                "editor.bone_switch"
            } else {
                "editor.bone_follow"
            })
            .into_owned(),
            Intent::Follow,
            doc.can_start_bone_follow(o),
        );
        if !mesh && follow {
            parts.push(t!("editor.bone_follow_first").into_owned())
        } else {
            add(
                o,
                "weight-bind",
                t!(if follow {
                    "editor.bone_swap_skin"
                } else if inherited {
                    "editor.bone_independent"
                } else {
                    "editor.bone_skin"
                })
                .into_owned(),
                Intent::Skin,
                if mesh {
                    !m.mesh(&o.id)?.vertex_ids.is_empty()
                } else {
                    m.transform(&o.id)?.part_id.is_some()
                },
            );
        }
    }
    Some(Controls {
        name: name.clone(),
        status: parts.join(" · "),
        actions,
    })
}
impl Action {
    fn run(&self, owner: &Entity<EditorView>, window: &mut Window, cx: &mut App) {
        owner.update(cx, |view, cx| {
            let Some(doc) = view.editor.active_id() else {
                return;
            };
            if !self.enabled
                || view.editor.edit_target() != EditTarget::Setup
                || view.modal
                || view.editor.gesture_active()
                || view.editor.picking_weight_bones()
                || Some(self.context) != AuthoringContext::capture(&view.editor)
                || !view.prepare_property_inputs(doc, window, cx)
            {
                return;
            }
            let e = &mut view.editor;
            if matches!(self.command, Intent::Follow)
                && !e
                    .document()
                    .is_some_and(|doc| doc.can_start_bone_follow(&self.object))
            {
                return;
            }
            let result = (|| {
                if e.workspace_selection() != std::slice::from_ref(&self.object) {
                    e.execute(C::SelectObject(self.object.clone()))?;
                }
                e.execute(C::SetTool(ToolId::BoneWeights))?;
                match self.command {
                    Intent::Follow => e.execute(C::StartBoneFollow)?,
                    Intent::Skin => e.execute(C::ToggleWeightBinding)?,
                    Intent::Edit => (),
                }
                Ok(())
            })();
            if result.is_ok()
                && e.picking_weight_bones()
                && let Some(dock) = &view.dock
            {
                use zipzi_editor_core::PanelKind::BoneTree;
                if dock.contains(BoneTree, cx) && !dock.displayed(BoneTree, cx) {
                    dock.show(BoneTree, None, window, cx);
                }
            }
            view.complete_edit(result, cx);
        });
    }
}
pub(super) fn inspector(
    owner: &Entity<EditorView>,
    object: &ObjectRef,
    cx: &App,
) -> Option<AnyElement> {
    let e = &owner.read(cx).editor;
    if e.workspace_selection() != std::slice::from_ref(object) {
        return None;
    }
    let data = controls(e, object)?;
    Some(
        div()
            .px_2()
            .py_1()
            .child(format!("{} · {}", t!("editor.bone_control"), data.status))
            .into_any_element(),
    )
}

/// The weight tool already edits skinned objects directly.
pub(crate) fn toolbar(owner: &Entity<EditorView>, disabled: bool, cx: &App) -> Option<AnyElement> {
    let editor = &owner.read(cx).editor;
    let [object] = editor.workspace_selection() else {
        return None;
    };
    if editor.edit_target() != EditTarget::Setup
        || editor.editing_context() != Some(zipzi_editor_core::EditingContext::Modeling)
        || editor
            .document()?
            .skeletal_document()
            .geometry_skinning(&object.id)
            .is_some()
    {
        return None;
    }
    let data = controls(editor, object)?;
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .child(data.status);
    for action in data.actions {
        let weak = owner.downgrade();
        row = row.child(
            compact::button(Button::new(action.id))
                .xsmall()
                .label(action.label.clone())
                .tooltip(action.hint.clone())
                .disabled(disabled || !action.enabled)
                .on_click(move |_, window, cx| {
                    if let Some(owner) = weak.upgrade() {
                        action.run(&owner, window, cx)
                    }
                }),
        );
    }
    Some(row.into_any_element())
}
pub(crate) fn menu(
    mut menu: PopupMenu,
    owner: &Entity<EditorView>,
    object: &ObjectRef,
    cx: &App,
) -> PopupMenu {
    let Some(data) = controls(&owner.read(cx).editor, object) else {
        return menu;
    };
    for action in data.actions {
        let weak = owner.downgrade();
        menu = menu.item(
            PopupMenuItem::new(format!("{} · {}", data.name, action.label))
                .disabled(!action.enabled)
                .on_click(move |_, window, cx| {
                    if let Some(owner) = weak.upgrade() {
                        action.run(&owner, window, cx)
                    }
                }),
        );
    }
    menu
}
impl EditorView {
    pub(crate) fn confirm_binding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.picking_bone_follow() {
            if self.editor.weight_binding_count().is_some_and(|n| n > 0) {
                let result = self.editor.execute(C::ToggleWeightBinding);
                self.complete_edit(result, cx);
            }
            return;
        }
        let Some(request) = self.editor.bone_follow_move() else {
            return;
        };
        let result = self.editor.execute(C::CancelBoneBinding);
        let ok = result.is_ok();
        self.complete_edit(result, cx);
        if ok
            && let (Some(document), Some(context)) = (
                self.editor.active_id(),
                AuthoringContext::capture(&self.editor),
            )
        {
            let owner = cx.entity().downgrade();
            window.defer(cx, move |window, cx| {
                super::sorting::reparent::open(
                    owner,
                    document,
                    context,
                    request.sources.clone(),
                    Some(request),
                    window,
                    cx,
                )
            });
        }
    }
}
