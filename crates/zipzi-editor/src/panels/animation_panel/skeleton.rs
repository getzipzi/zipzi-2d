//! Rig setup controls beside the native motion library. Playback and scrubbing
//! use the same motion selection, clock and background worker as other motions.
use super::*;
use gpui_kit::component::{
    dialog::DialogButtonProps,
    input::{Input, InputState},
    menu::{DropdownMenu, PopupMenuItem},
};
use zipzi_core::skeleton::BoneLocal;
use zipzi_editor_core::EditorCommand;

impl AnimationPanel {
    pub(super) fn skeletal_controls(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let owner = self.owner.upgrade()?;
        let view = owner.read(cx);
        let document = view.editor.document()?;
        let id = view.editor.active_id()?;
        let revision = document.model_generation();
        let snapshot = document.skeletal_document();
        let rig = snapshot.rig()?;
        let bone = self
            .selected_bone
            .as_ref()
            .and_then(|id| rig.bones.iter().find(|b| &b.id == id))
            .or_else(|| rig.bones.first())?;
        let bone_id = bone.id.clone();
        let local = bone.setup;
        let title = bone.name.clone();
        let disabled = view.modal || view.editor.is_busy() || window.has_active_dialog(cx);
        let selected = cx.entity().downgrade();
        let list = snapshot.clone();
        let bones = Button::new("skeletal-bones")
            .small()
            .label(format!("{} · {}", t!("skeletal.bone"), bone.name))
            .disabled(disabled)
            .dropdown_menu(move |mut menu, _, _| {
                for b in &list.rig().expect("rig menu").bones {
                    let panel = selected.clone();
                    let key = b.id.clone();
                    menu = menu.item(PopupMenuItem::new(b.name.clone()).on_click(
                        move |_, _, cx| {
                            let _ = panel.update(cx, |p, cx| {
                                p.selected_bone = Some(key.clone());
                                cx.notify();
                            });
                        },
                    ));
                }
                menu
            });
        let skin_owner = self.owner.clone();
        let skins = Button::new("skeletal-skins")
            .small()
            .label(t!("skeletal.skins").into_owned())
            .disabled(disabled)
            .dropdown_menu(move |mut menu, _, _| {
                let rig = snapshot.rig().expect("rig menu");
                for skin in &rig.skins {
                    let active = rig.setup_skins.contains(&skin.id);
                    let mut next = rig.setup_skins.clone();
                    if active {
                        next.retain(|s| s != &skin.id);
                    } else {
                        next.push(skin.id.clone());
                    }
                    let owner = skin_owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(skin.name.clone())
                            .checked(active)
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |v, cx| {
                                    if v.editor.active_id() != Some(id)
                                        || !v.prepare_property_inputs(id, window, cx)
                                    {
                                        return;
                                    }
                                    let result = v.editor.execute_for(
                                        id,
                                        EditorCommand::SetSetupSkins {
                                            skins: next.clone(),
                                            expected_revision: revision,
                                        },
                                    );
                                    v.complete_edit(result, cx);
                                });
                            }),
                    );
                }
                menu
            });
        let editor = self.owner.clone();
        let edit = Button::new("skeletal-setup")
            .small()
            .label(t!("skeletal.setup").into_owned())
            .disabled(disabled)
            .on_click(move |_, window, cx| {
                let ready = editor
                    .update(cx, |v, cx| {
                        v.editor.active_id() == Some(id)
                            && v.prepare_property_inputs(id, window, cx)
                    })
                    .unwrap_or(false);
                if !ready {
                    return;
                }
                let nums = [
                    local.x,
                    local.y,
                    local.rotation,
                    local.scale_x,
                    local.scale_y,
                    local.shear_x,
                    local.shear_y,
                ];
                let inputs = nums
                    .map(|v| cx.new(|cx| InputState::new(window, cx).default_value(v.to_string())));
                let editor = editor.clone();
                let bone = bone_id.clone();
                let title = title.clone();
                window.open_dialog(cx, move |dialog, _, _| {
                    let editor = editor.clone();
                    let bone = bone.clone();
                    let values = inputs.clone();
                    let form = [
                        "X",
                        "Y",
                        "Rotation (°)",
                        "Scale X",
                        "Scale Y",
                        "Shear X (°)",
                        "Shear Y (°)",
                    ]
                    .iter()
                    .zip(&inputs)
                    .fold(
                        div().flex().flex_col().gap_1(),
                        |form, (label, input)| {
                            form.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().w(px(96.)).child(*label))
                                    .child(Input::new(input).small()),
                            )
                        },
                    );
                    dialog
                        .title(title.clone())
                        .child(form)
                        .button_props(
                            DialogButtonProps::default().ok_text(t!("skeletal.apply").into_owned()),
                        )
                        .on_ok(move |_, _, cx| {
                            let parsed = values.each_ref().map(|v| {
                                v.read(cx)
                                    .value()
                                    .trim()
                                    .parse::<f32>()
                                    .ok()
                                    .filter(|v| v.is_finite())
                            });
                            let [
                                Some(x),
                                Some(y),
                                Some(rotation),
                                Some(scale_x),
                                Some(scale_y),
                                Some(shear_x),
                                Some(shear_y),
                            ] = parsed
                            else {
                                return false;
                            };
                            editor
                                .update(cx, |v, cx| {
                                    if v.editor.active_id() != Some(id) {
                                        return false;
                                    }
                                    let result = v.editor.execute_for(
                                        id,
                                        EditorCommand::SetBoneSetup {
                                            bone: bone.clone(),
                                            local: BoneLocal {
                                                x,
                                                y,
                                                rotation,
                                                scale_x,
                                                scale_y,
                                                shear_x,
                                                shear_y,
                                            },
                                            expected_revision: revision,
                                        },
                                    );
                                    let ok = result.is_ok();
                                    v.complete_edit(result, cx);
                                    ok
                                })
                                .unwrap_or(false)
                        })
                });
            });
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .p_1()
                .child(bones)
                .child(skins)
                .child(edit)
                .into_any_element(),
        )
    }
}
