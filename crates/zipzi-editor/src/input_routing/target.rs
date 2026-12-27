use zipzi_editor_core::{
    Command, CommandId, CommandScope, CommandSource, CommandTarget, TimelineBinding,
    ViewportBinding,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LocalTarget {
    Panel(zipzi_editor_core::PanelKind),
    Viewport(ViewportBinding),
    Timeline(TimelineBinding),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InputTarget {
    pub local: LocalTarget,
    pub idle_escape: Option<CommandId>,
    pub bone_transform: bool,
}
impl InputTarget {
    pub fn new(local: LocalTarget) -> Self {
        Self {
            local,
            idle_escape: None,
            bone_transform: false,
        }
    }
}

pub(crate) fn command_at(
    view: &crate::EditorView,
    cx: &gpui_kit::App,
    id: CommandId,
    target: Option<LocalTarget>,
) -> Command {
    let editor = &view.editor;
    if id.is_object_clipboard()
        && let Some(LocalTarget::Panel(panel)) = target
    {
        use zipzi_editor_core::PanelKind::*;
        if matches!(panel, Assets | AnimationPose) {
            let section = if panel == AnimationPose {
                Some(zipzi_editor_core::AssetKind::Pose)
            } else {
                view.dock
                    .as_ref()
                    .and_then(|d| d.assets.read(cx).management_section(cx))
            };
            return Command {
                id,
                source: CommandSource::Shortcut,
                target: editor
                    .active_id()
                    .zip(section)
                    .map(|(document, section)| CommandTarget::AnimationLibrary {
                        document,
                        section,
                    })
                    .unwrap_or(CommandTarget::Unavailable),
            };
        }
        if editor.editing_context() == Some(zipzi_editor_core::EditingContext::Animation)
            && panel != Properties
        {
            return Command {
                id,
                source: CommandSource::Shortcut,
                target: CommandTarget::Unavailable,
            };
        }
        if id != CommandId::PasteObjects {
            use zipzi_editor_core::ObjectKind as K;
            let inspected = editor
                .document()
                .and_then(|doc| doc.context().inspected.as_ref())
                .map(|o| o.kind);
            let local = match panel {
                Relations => inspected.is_some_and(K::is_reference_metadata),
                Resources => matches!(inspected, Some(K::Texture | K::Attachment)),
                Glue => inspected == Some(K::Glue),
                Skins => inspected == Some(K::Skin),
                DrawOrder => matches!(
                    inspected,
                    Some(K::Part | K::Mesh | K::Slot | K::DrawOrderGroup)
                ),
                _ => true,
            };
            if !local {
                return Command {
                    id,
                    source: CommandSource::Shortcut,
                    target: CommandTarget::Unavailable,
                };
            }
        }
        let projection = match panel {
            Parameters => Some(zipzi_editor_core::PaletteProjection::Parameters),
            PartsTree | Deformers | BoneTree | DrawOrder | Skins | Glue | Resources | Relations
            | Properties => None,
            _ => {
                return Command {
                    id,
                    source: CommandSource::Shortcut,
                    target: CommandTarget::Unavailable,
                };
            }
        };
        if let Some(projection) = projection {
            return Command {
                id,
                source: CommandSource::Shortcut,
                target: editor
                    .active_id()
                    .map(|document| CommandTarget::Hierarchy {
                        document,
                        projection,
                    })
                    .unwrap_or(CommandTarget::Unavailable),
            };
        }
    }
    match (id.spec().scope, target) {
        (CommandScope::Objects, Some(LocalTarget::Viewport(binding))) => {
            editor.command_for_viewport(id, binding, CommandSource::Shortcut)
        }
        (CommandScope::Objects, Some(LocalTarget::Panel(panel)))
            if matches!(
                panel,
                zipzi_editor_core::PanelKind::PartsTree
                    | zipzi_editor_core::PanelKind::Deformers
                    | zipzi_editor_core::PanelKind::BoneTree
            ) =>
        {
            Command {
                id,
                source: CommandSource::Shortcut,
                target: editor
                    .active_id()
                    .map(|document| CommandTarget::Hierarchy {
                        document,
                        projection: if panel == zipzi_editor_core::PanelKind::Deformers {
                            zipzi_editor_core::PaletteProjection::Deformation
                        } else if panel == zipzi_editor_core::PanelKind::BoneTree {
                            zipzi_editor_core::PaletteProjection::Skeleton
                        } else {
                            zipzi_editor_core::PaletteProjection::Organization
                        },
                    })
                    .unwrap_or(CommandTarget::Unavailable),
            }
        }
        (CommandScope::Objects, Some(LocalTarget::Panel(panel))) if object_panel(panel) => {
            Command {
                id,
                source: CommandSource::Shortcut,
                target: editor
                    .active_id()
                    .map(CommandTarget::Document)
                    .unwrap_or(CommandTarget::Unavailable),
            }
        }
        (CommandScope::Objects, _) => Command {
            id,
            source: CommandSource::Shortcut,
            target: CommandTarget::Unavailable,
        },
        (CommandScope::Viewport, Some(LocalTarget::Viewport(binding))) => {
            editor.command_for_viewport(id, binding, CommandSource::Shortcut)
        }
        (CommandScope::Timeline, Some(LocalTarget::Timeline(binding))) => {
            editor.command_for_timeline(id, binding, CommandSource::Shortcut)
        }
        (CommandScope::Viewport | CommandScope::Timeline, _) => Command {
            id,
            source: CommandSource::Shortcut,
            target: CommandTarget::Unavailable,
        },
        (CommandScope::Document, Some(LocalTarget::Viewport(binding))) => Command {
            id,
            source: CommandSource::Shortcut,
            target: CommandTarget::Document(binding.document),
        },
        _ => editor.command(id).with_source(CommandSource::Shortcut),
    }
}

pub(super) fn object_panel(panel: zipzi_editor_core::PanelKind) -> bool {
    use zipzi_editor_core::PanelKind::*;
    matches!(
        panel,
        PartsTree
            | Deformers
            | BoneTree
            | DrawOrder
            | Parameters
            | Properties
            | Keyforms
            | Skins
            | Constraints
            | BlendShapes
            | Glue
            | Pose
            | Resources
            | Relations
            | Assets
            | AnimationPose
    )
}
