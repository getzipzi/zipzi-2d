//! Explicit scene projection creation shared by row menus, toolbars, native
//! menus and configured shortcuts. The core owns defaults and placement.
use super::*;
use zipzi_editor_core::{Command, CommandId, PaletteProjection, SceneObjectType};

pub(crate) const COMMANDS: [CommandId; 7] = [
    CommandId::CreatePart,
    CommandId::CreateMesh,
    CommandId::CreateWarp,
    CommandId::CreateRotation,
    CommandId::CreateBone,
    CommandId::CreateSlot,
    CommandId::CreatePlaceholder,
];

pub(crate) const DEFORMATION_COMMANDS: [CommandId; 3] = [
    CommandId::CreateDeformationMesh,
    CommandId::CreateDeformationWarp,
    CommandId::CreateDeformationRotation,
];
pub(crate) fn all_commands() -> impl Iterator<Item = CommandId> {
    COMMANDS.into_iter().chain(DEFORMATION_COMMANDS).chain([
        CommandId::CreateBoneTreeMesh,
        CommandId::CreateOffscreen,
        CommandId::CreateSkin,
    ])
}

pub(crate) fn default_name(kind: SceneObjectType) -> String {
    t!(match kind {
        SceneObjectType::Bone => "skeletal.bone",
        SceneObjectType::Skin => "skeletal.skin",
        SceneObjectType::Slot => "skeletal.slot",
        SceneObjectType::Placeholder => "skeletal.placeholder",
        SceneObjectType::Part => "editor.tree_type_part",
        SceneObjectType::Mesh => "editor.tree_type_mesh",
        SceneObjectType::Warp => "editor.tree_type_warp",
        SceneObjectType::Rotation => "editor.tree_type_rotation",
        SceneObjectType::Offscreen => "editor.tree_type_offscreen",
    })
    .into_owned()
}

pub(crate) fn creation_error(error: &anyhow::Error) -> String {
    match super::error_code(error) {
        Some("OFFSCREEN_REQUIRES_PART") => t!("authoring.offscreen_requires_part").into_owned(),
        Some("MISSING_RIG") => t!("skeletal.need_rig").into_owned(),
        Some("SELECT_MESH_BONE_OR_SLOT") => t!("editor.select_mesh_bone_or_slot").into_owned(),
        Some("SELECT_SLOT_BONE") => t!("skeletal.select_bone").into_owned(),
        Some("SELECT_PLACEHOLDER_SLOT") => t!("skeletal.select_slot").into_owned(),
        Some("EXPECTED_BONE_OR_PART") => t!("authoring.expected_bone_or_part").into_owned(),
        _ => super::authoring_error(error),
    }
}

impl EditorView {
    pub(crate) fn handle_scene_creation_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(kind), Some(document)) = (command.id.scene_creation_type(), command.document())
        else {
            return;
        };
        if self.editor.active_id() != Some(document) {
            return;
        }
        // Capture the same scene selection as the toolbar before input
        // settlement can notify another control. The command names its projection.
        let selection = self.editor.document().unwrap().context().selections.clone();
        let Some(context) = AuthoringContext::capture(&self.editor) else {
            return;
        };
        self.create_scene_object(
            context,
            command.id.scene_creation_projection().unwrap(),
            kind,
            &selection,
            window,
            cx,
        );
    }

    pub(crate) fn create_scene_object(
        &mut self,
        context: AuthoringContext,
        projection: PaletteProjection,
        kind: SceneObjectType,
        selection: &[ObjectRef],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = default_name(kind);
        use gpui_kit::component::select::{SearchableVec, Select, SelectState};
        let choose_skin = self.editor.document().and_then(|doc| {
            if kind != SceneObjectType::Mesh {
                return None;
            }
            let under = doc.mesh_creation_target(projection, selection)?;
            let model = doc.skeletal_document();
            if under.kind != zipzi_contract::authoring::ObjectKind::Slot
                || model.skin_settings().default_skin_id.is_some()
                || model.skin_order().is_empty()
            {
                return None;
            }
            let choices = model
                .skin_order()
                .iter()
                .filter_map(|id| {
                    model.mesh_creation_parents(&under, Some(id)).ok()?;
                    Some(crate::properties::Choice {
                        label: model.skin(id)?.name.clone().into(),
                        value: id.clone(),
                    })
                })
                .collect::<Vec<_>>();
            Some(cx.new(|cx| {
                SelectState::new(SearchableVec::new(choices), None, window, cx).searchable(true)
            }))
        });
        if choose_skin.is_some()
            || matches!(
                kind,
                SceneObjectType::Slot | SceneObjectType::Skin | SceneObjectType::Placeholder
            )
        {
            use gpui_kit::component::input::{Input, InputState};
            let input = cx.new(|cx| InputState::new(window, cx).default_value(name.clone()));
            let selection = selection.to_vec();
            let owner = cx.weak_entity();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let owner = owner.clone();
                let input = input.clone();
                let selection = selection.clone();
                let picker = choose_skin.clone();
                dialog
                    .confirm()
                    .title(name.clone())
                    .child(Input::new(&input).id("rig-object-name"))
                    .when_some(picker.as_ref(), |dialog, picker| {
                        dialog.child(t!("skeletal.choose_mapping_skin")).child(
                            crate::ui::compact::select(Select::new(picker)).id("mesh-mapping-skin"),
                        )
                    })
                    .on_ok(move |_, window, cx| {
                        let skin = picker
                            .as_ref()
                            .and_then(|p| p.read(cx).selected_value().cloned());
                        if picker.is_some() && skin.is_none() {
                            return false;
                        }
                        let name = input.read(cx).value().trim().to_owned();
                        if name.is_empty() {
                            return false;
                        }
                        let owner = owner.clone();
                        let selection = selection.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                view.create_named_scene_object(
                                    context, projection, kind, &selection, name, skin, window, cx,
                                );
                            });
                        });
                        true
                    })
            });
        } else {
            self.create_named_scene_object(
                context, projection, kind, selection, name, None, window, cx,
            );
        }
    }

    fn create_named_scene_object(
        &mut self,
        context: AuthoringContext,
        projection: PaletteProjection,
        kind: SceneObjectType,
        selection: &[ObjectRef],
        name: String,
        skin: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = context.editing.document;
        let result = self
            .execute_authoring(context, window, cx, |editor, document| {
                let plan = if let Some(skin) = skin {
                    let doc = editor
                        .document()
                        .ok_or_else(|| anyhow::anyhow!("No active document"))?;
                    let under = doc
                        .mesh_creation_target(projection, selection)
                        .ok_or_else(|| anyhow::anyhow!("Missing target Slot"))?;
                    doc.plan_targeted_mesh(projection, under, name, Some(skin))?
                } else {
                    editor.plan_scene_object_creation_in(projection, kind, name, selection)?
                };
                editor.execute_scene_object_creation(document, &plan)
            })
            .and_then(|result| {
                self.present_authoring_result(
                    document,
                    &result,
                    AuthoringPresentation::Created {
                        kind: kind.object_kind(),
                        projection: Some(projection),
                    },
                    window,
                    cx,
                )
            });
        match result {
            Ok(_) => {
                // Input settlement may have restored invalid text and reported
                // why. A successful creation must keep that feedback visible.
                self.redraw(cx);
            }
            Err(error) => self.set_edit_error(creation_error(&error), cx),
        }
    }
}
