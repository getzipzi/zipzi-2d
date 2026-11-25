use super::*;
use gpui_kit::component::input::{Input, InputState};
use zipzi_core::skeleton::BoneLocal;
use zipzi_editor_core::EditorCommand;

impl PropertiesPanel {
    pub(super) fn bone_setup(
        &self,
        object: &ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dialog_open = window.has_active_dialog(cx);
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let view = owner.read(cx);
        let (Some(document), Some(id)) = (view.editor.document(), view.editor.active_id()) else {
            return div().into_any_element();
        };
        let snapshot = document.skeletal_document();
        let Some(bone) = snapshot
            .rig()
            .and_then(|rig| rig.bones.iter().find(|b| b.id == object.id))
        else {
            return div().into_any_element();
        };
        let revision = document.model_generation();
        let local = bone.setup;
        let title = bone.name.clone();
        let bone = bone.clone();
        let disabled = view.modal
            || view.editor.is_busy()
            || view.editor.exiting()
            || dialog_open
            || document.object_state(object).locked();
        let editor = self.owner.clone();
        Button::new("skeletal-setup")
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
                let name =
                    cx.new(|cx| InputState::new(window, cx).default_value(bone.name.clone()));
                let nums = [
                    bone.length,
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
                let bone = bone.clone();
                let title = title.clone();
                window.open_alert_dialog(cx, move |dialog, _, _| {
                    let editor = editor.clone();
                    let bone = bone.clone();
                    let values = inputs.clone();
                    let name = name.clone();
                    let form = [
                        ("bone-setup-length", "Length"),
                        ("bone-setup-x", "X"),
                        ("bone-setup-y", "Y"),
                        ("bone-setup-rotation", "Rotation (°)"),
                        ("bone-setup-scale-x", "Scale X"),
                        ("bone-setup-scale-y", "Scale Y"),
                        ("bone-setup-shear-x", "Shear X (°)"),
                        ("bone-setup-shear-y", "Shear Y (°)"),
                    ]
                    .into_iter()
                    .zip(&inputs)
                    .fold(
                        div().flex().flex_col().gap_1().child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(96.)).child(t!("properties.name")))
                                .child(Input::new(&name).id("bone-setup-name").small()),
                        ),
                        |form, ((id, label), input)| {
                            form.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().w(px(96.)).child(label))
                                    .child(Input::new(input).id(id).small()),
                            )
                        },
                    );
                    dialog
                        .confirm()
                        .title(title.clone())
                        .child(form)
                        .ok_text(t!("skeletal.apply").into_owned())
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
                                Some(length),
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
                            let name = name.read(cx).value().trim().to_owned();
                            if name.is_empty() {
                                return false;
                            }
                            editor
                                .update(cx, |v, cx| {
                                    if v.editor.active_id() != Some(id) {
                                        return false;
                                    }
                                    let result = v.editor.execute_for(
                                        id,
                                        EditorCommand::SetBoneSetup {
                                            bone: zipzi_core::skeleton::Bone {
                                                name,
                                                length,
                                                setup: BoneLocal {
                                                    x,
                                                    y,
                                                    rotation,
                                                    scale_x,
                                                    scale_y,
                                                    shear_x,
                                                    shear_y,
                                                },
                                                ..bone.clone()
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
            })
            .into_any_element()
    }
}
