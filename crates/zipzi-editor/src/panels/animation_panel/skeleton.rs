//! Rig setup controls beside the native motion library. Playback and scrubbing
//! use the same motion selection, clock and background worker as other motions.
use super::*;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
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
        snapshot.rig()?;
        let disabled = view.modal || view.editor.is_busy() || window.has_active_dialog(cx);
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
        Some(skins.into_any_element())
    }
}
