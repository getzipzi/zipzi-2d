use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandScope {
    Window,
    Document,
    Viewport,
    Timeline,
    Property,
    Palette,
    Objects,
}
impl CommandScope {
    pub fn overlaps(self, other: Self) -> bool {
        use CommandScope::*;
        self == other
            || matches!(
                (self, other),
                (Window, _)
                    | (_, Window)
                    | (Document, Viewport | Timeline | Palette | Objects)
                    | (Viewport | Timeline | Palette | Objects, Document)
                    | (Objects, Viewport | Palette)
                    | (Viewport | Palette, Objects)
            )
    }
}

/// Where a dispatched command binds, independent of shortcut conflict scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandTargetKind {
    Window,
    Document,
    Viewport,
    Timeline,
    Objects,
}

#[derive(Clone, Copy)]
pub struct CommandSpec {
    pub id: CommandId,
    pub label: &'static str,
    pub scope: CommandScope,
    pub target: CommandTargetKind,
    pub repeat: bool,
    pub keys: &'static [&'static str],
}
macro_rules! target_kind {
    ($scope:ident, $target:ident) => {
        CommandTargetKind::$target
    };
    (Property) => {
        CommandTargetKind::Document
    };
    (Palette) => {
        CommandTargetKind::Document
    };
    ($scope:ident) => {
        CommandTargetKind::$scope
    };
}

macro_rules! specs {
    ($(
        $(#[$attribute:meta])*
        ($id:ident, $label:literal, $scope:ident $(=> $target:ident)?,
            $repeat:literal, [$($key:literal),*])
    ),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum CommandId {
            $($(#[$attribute])* $id,)*
        }

        pub const COMMANDS: &[CommandSpec] = &[$(
            CommandSpec {
                id: CommandId::$id,
                label: $label,
                scope: CommandScope::$scope,
                target: target_kind!($scope $(, $target)?),
                repeat: $repeat,
                keys: &[$($key),*],
            },
        )*];
    };
}

specs![
    #[serde(rename = "workspace.modeling")]
    (ModelingWorkspace, "dock.model_layout", Window, false, []),
    #[serde(rename = "workspace.animation")]
    (AnimationWorkspace, "dock.default_layout", Window, false, []),
    #[serde(rename = "animation.play-pause")]
    (
        PlayPause,
        "workspace.play_pause",
        Document,
        false,
        ["space"]
    ),
    #[serde(rename = "animation.rewind")]
    (RewindAnimation, "workspace.rewind", Document, false, []),
    #[serde(rename = "animation.clear-expression")]
    (
        ClearExpression,
        "workspace.clear_expression",
        Document,
        false,
        []
    ),
    #[serde(rename = "animation.reset")]
    (
        ResetAnimation,
        "workspace.reset_preview",
        Document,
        false,
        []
    ),
    #[serde(rename = "panel.function-editor")]
    (FunctionEditor, "timeline.editor", Window, false, ["f9"]),
    #[serde(rename = "timeline.key-selection")]
    (TimelineKeySelection, "shortcuts.key_timeline", Timeline, false, ["k"]),
    #[serde(rename = "timeline.select-all")]
    (TimelineSelectAll, "menu.select_all", Timeline, false, ["secondary-a"]),
    #[serde(rename = "timeline.delete")]
    (
        TimelineDelete,
        "timeline.delete",
        Timeline,
        false,
        ["backspace", "delete"]
    ),
    #[serde(rename = "objects.copy")]
    (CopyObjects, "object_clipboard.copy", Objects, false, ["secondary-c"]),
    #[serde(rename = "objects.paste")]
    (PasteObjects, "object_clipboard.paste", Objects, false, ["secondary-v"]),
    #[serde(rename = "objects.duplicate")]
    (DuplicateObjects, "object_clipboard.duplicate", Objects, false, ["secondary-j"]),
    #[serde(rename = "timeline.copy")]
    (
        TimelineCopy,
        "timeline.copy",
        Timeline,
        false,
        ["secondary-c"]
    ),
    #[serde(rename = "timeline.paste")]
    (
        TimelinePaste,
        "timeline.paste",
        Timeline,
        false,
        ["secondary-v"]
    ),
    #[serde(rename = "timeline.previous-frame")]
    (
        TimelinePreviousFrame,
        "timeline.previous_frame",
        Timeline,
        true,
        ["left"]
    ),
    #[serde(rename = "timeline.next-frame")]
    (
        TimelineNextFrame,
        "timeline.next_frame",
        Timeline,
        true,
        ["right"]
    ),
    #[serde(rename = "timeline.previous-key")]
    (
        TimelinePreviousKey,
        "timeline.previous_key",
        Timeline,
        true,
        ["secondary-left"]
    ),
    #[serde(rename = "timeline.next-key")]
    (
        TimelineNextKey,
        "timeline.next_key",
        Timeline,
        true,
        ["secondary-right"]
    ),
    #[serde(rename = "timeline.start")]
    (
        TimelineStart,
        "timeline.jump_start",
        Timeline,
        false,
        ["shift-left"]
    ),
    #[serde(rename = "timeline.end")]
    (
        TimelineEnd,
        "timeline.jump_end",
        Timeline,
        false,
        ["shift-right"]
    ),
    #[serde(rename = "file.new")]
    (New, "menu.new", Window, false, ["secondary-n"]),
    #[serde(rename = "file.open")]
    (Open, "menu.open", Window, false, ["secondary-o"]),
    #[serde(rename = "file.import-model3")]
    (ImportModel3, "menu.import_model3", Window, false, []),
    #[serde(rename = "workspace.settings")]
    (Settings, "settings.title", Window, false, ["secondary-,"]),
    #[serde(rename = "file.import-spine")]
    (ImportSpine, "menu.import_spine", Window, false, []),
    #[serde(rename = "file.import-psd")]
    (ImportPsd, "menu.import_psd", Window, false, []),
    #[serde(rename = "file.preflight-runtime")]
    (PreflightRuntime, "menu.preflight_runtime", Document, false, []),
    #[serde(rename = "file.export-runtime")]
    (ExportRuntime, "menu.export_runtime", Document, false, []),
    #[serde(rename = "file.export-animation")]
    (ExportAnimation, "menu.export_animation", Document, false, []),
    #[serde(rename = "file.preflight-spine")]
    (PreflightSpine, "menu.preflight_spine", Document, false, []),
    #[serde(rename = "file.export-spine")]
    (ExportSpine, "menu.export_spine", Document, false, []),
    #[serde(rename = "file.export-psd")]
    (ExportPsd, "menu.export_psd", Document, false, []),
    #[serde(rename = "file.save")]
    (Save, "menu.save", Window => Document, false, ["secondary-s"]),
    #[serde(rename = "file.save-as")]
    (SaveAs, "menu.save_as", Window => Document, false, ["secondary-shift-s"]),
    #[serde(rename = "file.save-upgrade-copy")]
    (SaveUpgradeCopy, "menu.save_upgrade_copy", Window => Document, false, []),
    #[serde(rename = "document.close")]
    (Close, "menu.close_document", Window => Document, false, ["secondary-w"]),
    #[serde(rename = "workspace.quit")]
    (Quit, "app.quit", Window, false, ["secondary-q"]),
    #[serde(rename = "document.previous")]
    (
        Previous,
        "menu.previous_document",
        Window,
        false,
        ["ctrl-shift-tab"]
    ),
    #[serde(rename = "document.next")]
    (Next, "menu.next_document", Window, false, ["ctrl-tab"]),
    #[serde(rename = "edit.undo")]
    (Undo, "menu.undo", Document, false, ["secondary-z"]),
    #[serde(rename = "edit.redo")]
    (Redo, "menu.redo", Document, false, ["secondary-shift-z"]),
    #[serde(rename = "edit.delete-object")]
    (
        DeleteObject,
        "authoring.delete_object",
        Objects,
        false,
        ["backspace", "delete"]
    ),
    #[serde(rename = "edit.deselect")]
    (Deselect, "menu.deselect", Document, false, ["secondary-d"]),
    #[serde(rename = "edit.select-all")]
    (
        SelectAll,
        "menu.select_all",
        Viewport,
        false,
        ["secondary-a"]
    ),
    #[serde(rename = "palette.move-up")]
    (
        PaletteMoveUp,
        "authoring.move_up",
        Palette,
        true,
        ["alt-up"]
    ),
    #[serde(rename = "palette.move-down")]
    (
        PaletteMoveDown,
        "authoring.move_down",
        Palette,
        true,
        ["alt-down"]
    ),
    #[serde(rename = "palette.move-to")]
    (PaletteMoveTo, "authoring.move_to", Palette, false, ["secondary-shift-j"]),
    #[serde(rename = "scene.create-part")]
    (CreatePart, "authoring.new_part", Document, false, []),
    #[serde(rename = "physics-group.create")]
    (CreatePhysicsGroup, "physics.add_group", Document, false, []),
    #[serde(rename = "pose-group.create")]
    (
        CreatePoseGroup,
        "authoring.new_pose_group",
        Document,
        false,
        []
    ),
    #[serde(rename = "pose-entry.create")]
    (
        CreatePoseEntry,
        "authoring.new_pose_entry",
        Document,
        false,
        []
    ),
    #[serde(rename = "pose-link.create")]
    (
        CreatePoseLink,
        "authoring.new_pose_link",
        Document,
        false,
        []
    ),
    #[serde(rename = "motion.create")]
    (CreateMotion, "timeline.new_motion", Document, false, []),
    #[serde(rename = "motion-group.create")]
    (
        CreateMotionGroup,
        "authoring.new_motion_group",
        Document,
        false,
        []
    ),
    #[serde(rename = "expression.create")]
    (
        CreateExpression,
        "authoring.new_expression",
        Document,
        false,
        []
    ),
    #[serde(rename = "expression-entry.create")]
    (
        CreateExpressionEntry,
        "authoring.new_expression_entry",
        Document,
        false,
        []
    ),
    #[serde(rename = "scene.create-mesh")]
    (CreateMesh, "authoring.new_mesh", Document, false, []),
    #[serde(rename = "scene.create-warp")]
    (CreateWarp, "authoring.new_warp", Document, false, []),
    #[serde(rename = "scene.create-rotation")]
    (
        CreateRotation,
        "authoring.new_rotation",
        Document,
        false,
        []
    ),
    #[serde(rename = "scene.create-bone")]
    (CreateBone, "authoring.new_bone", Document, false, []),
    #[serde(rename = "scene.create-slot")]
    (CreateSlot, "authoring.new_slot", Document, false, []),
    #[serde(rename = "scene.create-skin")]
    (CreateSkin, "authoring.new_skin", Document, false, []),
    #[serde(rename = "scene.create-placeholder")]
    (
        CreatePlaceholder,
        "authoring.new_placeholder",
        Document,
        false,
        []
    ),
    #[serde(rename = "scene.create-offscreen")]
    (
        CreateOffscreen,
        "authoring.new_offscreen",
        Document,
        false,
        []
    ),
    #[serde(rename = "skeleton.create-mesh")]
    (
        CreateBoneTreeMesh,
        "authoring.new_bone_tree_mesh",
        Document,
        false,
        []
    ),
    #[serde(rename = "deformation.create-mesh")]
    (
        CreateDeformationMesh,
        "authoring.new_deformation_mesh",
        Document,
        false,
        []
    ),
    #[serde(rename = "deformation.create-warp")]
    (
        CreateDeformationWarp,
        "authoring.new_deformation_warp",
        Document,
        false,
        []
    ),
    #[serde(rename = "deformation.create-rotation")]
    (
        CreateDeformationRotation,
        "authoring.new_deformation_rotation",
        Document,
        false,
        []
    ),
    #[serde(rename = "parameter.create")]
    (CreateParameter, "parameter.new", Document, false, []),
    #[serde(rename = "parameter.edit")]
    (EditParameter, "parameter.edit", Document, false, []),
    #[serde(rename = "parameter.delete")]
    (DeleteParameter, "parameter.delete", Document, false, []),
    #[serde(rename = "parameter-group.create")]
    (
        CreateParameterGroup,
        "parameter.new_group",
        Document,
        false,
        []
    ),
    #[serde(rename = "parameter-group.edit")]
    (
        EditParameterGroup,
        "parameter.edit_group",
        Document,
        false,
        []
    ),
    #[serde(rename = "parameter-group.delete")]
    (
        DeleteParameterGroup,
        "parameter.delete_group",
        Document,
        false,
        []
    ),
    #[serde(rename = "property.commit")]
    (
        CommitProperty,
        "menu.commit_property",
        Property,
        false,
        ["enter"]
    ),
    #[serde(rename = "property.cancel")]
    (
        CancelProperty,
        "menu.cancel_property",
        Property,
        false,
        ["escape"]
    ),
    #[serde(rename = "view.zoom-in")]
    (
        ZoomIn,
        "menu.zoom_in",
        Viewport,
        true,
        ["secondary-=", "secondary-+"]
    ),
    #[serde(rename = "draw-order.increase")]
    (
        IncreaseDrawOrder,
        "menu.increase_draw_order",
        Objects,
        true,
        ["="]
    ),
    #[serde(rename = "draw-order.decrease")]
    (
        DecreaseDrawOrder,
        "menu.decrease_draw_order",
        Objects,
        true,
        ["-"]
    ),
    #[serde(rename = "draw-order.increase-large")]
    (
        IncreaseDrawOrderLarge,
        "menu.increase_draw_order_large",
        Objects,
        true,
        ["shift-="]
    ),
    #[serde(rename = "draw-order.decrease-large")]
    (
        DecreaseDrawOrderLarge,
        "menu.decrease_draw_order_large",
        Objects,
        true,
        ["shift--"]
    ),
    #[serde(rename = "view.zoom-out")]
    (ZoomOut, "menu.zoom_out", Viewport, true, ["secondary--"]),
    #[serde(rename = "view.reset")]
    (
        ResetView,
        "menu.reset_view",
        Viewport,
        false,
        ["secondary-0"]
    ),
    #[serde(rename = "view.fit")]
    (FitView, "menu.fit_view", Viewport, false, ["secondary-shift-0"]),
    #[serde(rename = "view.isolate-selection")]
    (
        ToggleViewportIsolation,
        "dock.isolate_selection",
        Viewport,
        false,
        ["/"]
    ),
    #[serde(rename = "tool.select")]
    (SelectTool, "editor.tool_select", Viewport, false, ["v"]),
    #[serde(rename = "bone.set-parent")]
    (SetBoneParent, "authoring.bone_parent", Objects, false, ["p"]),
    #[serde(rename = "constraint.start-ik")]
    (StartIk, "editor.start_ik", Objects, false, ["i"]),
    #[serde(rename = "bone.translate")]
    (BoneTranslate, "editor.bone_translate", Viewport, false, ["t"]),
    #[serde(rename = "bone.rotate")]
    (BoneRotate, "editor.bone_rotate", Viewport, false, ["c"]),
    #[serde(rename = "bone.scale")]
    (BoneScale, "editor.bone_scale", Viewport, false, ["x"]),
    #[serde(rename = "bone.shear")]
    (BoneShear, "editor.bone_shear", Viewport, false, ["z"]),
    #[serde(rename = "view.key-selection")]
    (ViewportKeySelection, "shortcuts.key_viewport", Viewport, false, ["k"]),
    #[serde(rename = "bone.key-transform")]
    (BoneKeyTransform, "editor.bone_key_transform", Viewport, false, ["shift-k"]),
    #[serde(rename = "tool.lasso")]
    (LassoTool, "editor.tool_lasso", Viewport, false, ["l"]),
    #[serde(rename = "tool.brush-select")]
    (
        BrushSelectTool,
        "editor.tool_brush_select",
        Viewport,
        false,
        ["b"]
    ),
    #[serde(rename = "tool.draw-bone-chain")]
    (DrawBoneChain, "editor.draw_bone_chain", Viewport, false, ["n"]),
    #[serde(rename = "tool.generate-mesh")]
    (
        GenerateMesh,
        "editor.tool_generate_mesh",
        Viewport,
        false,
        ["shift-m"]
    ),
    #[serde(rename = "tool.manual-mesh")]
    (ManualMesh, "editor.tool_manual_mesh", Viewport, false, ["secondary-e"]),
    #[serde(rename = "tool.manual-lasso")]
    (ManualLasso, "editor.tool_manual_lasso", Viewport, false, []),
    #[serde(rename = "tool.manual-pad-source")]
    (
        ManualPadSource,
        "editor.tool_manual_pad_source",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.manual-select")]
    (
        ManualSelect,
        "editor.tool_manual_select",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.manual-create")]
    (
        ManualCreate,
        "editor.tool_manual_create",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.manual-delete")]
    (
        ManualDelete,
        "editor.tool_manual_delete",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.manual-reconnect")]
    (
        ManualReconnect,
        "editor.tool_manual_reconnect",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.manual-remove-selection")]
    (
        ManualRemoveSelection,
        "editor.tool_manual_remove_selection",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.manual-source-view")]
    (
        ManualSourceView,
        "editor.tool_manual_source_view",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.bone-weights")]
    (
        BoneWeightsTool,
        "editor.tool_bone_weights",
        Viewport,
        false,
        ["shift-b"]
    ),
    #[serde(rename = "tool.glue")]
    (GlueTool, "editor.tool_glue", Viewport, false, ["g"]),
    #[serde(rename = "tool.glue-stitch")]
    (GlueStitch, "editor.glue_stitch", Viewport, false, []),
    #[serde(rename = "tool.glue-edit-stitches")]
    (
        GlueEditStitches,
        "editor.glue_edit_points",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.glue-finish")]
    (GlueFinish, "editor.glue_done", Viewport, false, []),
    #[serde(rename = "tool.glue-weights")]
    (GlueWeights, "editor.glue_weights_tab", Viewport, false, []),
    #[serde(rename = "tool.glue-insert-point")]
    (
        GlueInsertPoint,
        "editor.glue_insert_point",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.glue-bind")]
    (GlueBind, "editor.glue_bind", Viewport, false, ["secondary-g"]),
    #[serde(rename = "tool.glue-unbind")]
    (GlueUnbind, "editor.glue_unbind", Viewport, false, ["secondary-shift-g"]),
    #[serde(rename = "tool.hand")]
    (HandTool, "editor.tool_hand", Viewport, false, ["h"]),
    #[serde(rename = "view.deformers")]
    (
        ToggleDeformers,
        "editor.show_deformers",
        Viewport,
        false,
        ["shift-w"]
    ),
    #[serde(rename = "view.bones")]
    (
        ToggleBones,
        "editor.show_bone_controls",
        Viewport,
        false,
        ["shift-h"]
    ),
    #[serde(rename = "view.ancestor-deformers")]
    (
        ToggleAncestorDeformers,
        "editor.show_ancestor_deformers",
        Viewport,
        false,
        []
    ),
    #[serde(rename = "tool.cancel")]
    (
        CancelGesture,
        "menu.cancel_gesture",
        Viewport,
        false,
        ["escape"]
    ),
    #[serde(rename = "panel.parts-tree")]
    (PartsTree, "editor.part_tree", Window, false, []),
    #[serde(rename = "panel.bone-tree")]
    (BoneTree, "editor.bone_tree", Window, false, ["f6"]),
    #[serde(rename = "panel.deformers")]
    (Deformers, "editor.deformer_tree", Window, false, []),
    #[serde(rename = "panel.parameters")]
    (Parameters, "editor.parameters", Window, false, []),
    #[serde(rename = "panel.properties")]
    (Properties, "editor.properties", Window, false, ["f7"]),
    #[serde(rename = "panel.draw-order")]
    (DrawOrder, "editor.draw_order", Window, false, []),
    #[serde(rename = "panel.relations")]
    (Relations, "editor.relations", Window, false, []),
    #[serde(rename = "panel.keyforms")]
    (Keyforms, "editor.keyforms", Window, false, []),
    #[serde(rename = "panel.blend-shapes")]
    (BlendShapes, "editor.blend_shapes", Window, false, []),
    #[serde(rename = "panel.skins")]
    (Skins, "skeletal.skins", Window, false, []),
    #[serde(rename = "panel.constraints")]
    (Constraints, "skeletal.constraints", Window, false, ["f8"]),
    #[serde(rename = "panel.glue")]
    (Glue, "editor.glue", Window, false, []),
    #[serde(rename = "panel.assets")]
    (Assets, "editor.assets", Window, false, []),
    #[serde(rename = "assets.search")]
    (SearchAssets, "editor.asset_command", Window, false, ["secondary-k"]),
    #[serde(rename = "panel.pose")]
    (Pose, "editor.pose", Window, false, []),
    #[serde(rename = "panel.resources")]
    (Resources, "editor.resources", Window, false, []),
    #[serde(rename = "layout.apply-live2d")]
    (
        ApplyLive2dLayout,
        "menu.apply_live2d_layout",
        Window,
        false,
        []
    ),
    #[serde(rename = "layout.apply-spine")]
    (
        ApplySpineLayout,
        "menu.apply_spine_layout",
        Window,
        false,
        []
    ),
    #[serde(rename = "shortcuts.reset")]
    (ResetShortcuts, "menu.reset_shortcuts", Window, false, []),
    #[serde(rename = "shortcuts.show")]
    (ShowShortcuts, "menu.shortcuts", Window, false, ["secondary-shift-k"]),
];
impl CommandId {
    pub fn is_object_clipboard(self) -> bool {
        matches!(
            self,
            Self::CopyObjects | Self::PasteObjects | Self::DuplicateObjects
        )
    }

    pub fn draw_order_step(self) -> Option<i32> {
        Some(match self {
            Self::IncreaseDrawOrder => 10,
            Self::DecreaseDrawOrder => -10,
            Self::IncreaseDrawOrderLarge => 100,
            Self::DecreaseDrawOrderLarge => -100,
            _ => return None,
        })
    }
    pub fn scene_creation_type(self) -> Option<crate::SceneObjectType> {
        use crate::SceneObjectType as T;
        Some(match self {
            Self::CreatePart => T::Part,
            Self::CreateMesh | Self::CreateDeformationMesh | Self::CreateBoneTreeMesh => T::Mesh,
            Self::CreateWarp | Self::CreateDeformationWarp => T::Warp,
            Self::CreateRotation | Self::CreateDeformationRotation => T::Rotation,
            Self::CreateBone => T::Bone,
            Self::CreateSlot => T::Slot,
            Self::CreateSkin => T::Skin,
            Self::CreatePlaceholder => T::Placeholder,
            Self::CreateOffscreen => T::Offscreen,
            _ => return None,
        })
    }
    pub fn scene_creation_projection(self) -> Option<crate::PaletteProjection> {
        self.scene_creation_type()?;
        Some(
            if matches!(
                self,
                Self::CreateDeformationMesh
                    | Self::CreateDeformationWarp
                    | Self::CreateDeformationRotation
            ) {
                crate::PaletteProjection::Deformation
            } else if matches!(
                self,
                Self::CreateBone
                    | Self::CreateSlot
                    | Self::CreatePlaceholder
                    | Self::CreateBoneTreeMesh
            ) {
                crate::PaletteProjection::Skeleton
            } else {
                crate::PaletteProjection::Organization
            },
        )
    }
    pub fn spec(self) -> &'static CommandSpec {
        &COMMANDS[self as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_follow_command_discriminants() {
        for (ordinal, spec) in COMMANDS.iter().enumerate() {
            assert_eq!(spec.id as usize, ordinal);
            assert_eq!(spec.id.spec().id, spec.id);
        }
        for id in [CommandId::Save, CommandId::SaveAs, CommandId::Close] {
            assert_eq!(id.spec().scope, CommandScope::Window);
            assert_eq!(id.spec().target, CommandTargetKind::Document);
        }
    }
}
