use super::support;
use zipzi_editor_core::*;

#[test]
fn scene_creation_commands_share_native_owner_availability_and_reject_stale_targets()
-> anyhow::Result<()> {
    let mut document = Document::new_blank()?;
    let plan = document.plan_scene_object_creation(SceneObjectType::Part, "Owner".into(), &[])?;
    let owner = document
        .execute_scene_object_creation(&plan)?
        .suggested_selection[0]
        .clone();
    let mut editor = crate::support::editor_from_document(document);
    let commands = [
        CommandId::CreatePart,
        CommandId::CreateMesh,
        CommandId::CreateWarp,
        CommandId::CreateBone,
        CommandId::CreateOffscreen,
    ];
    for id in commands {
        assert_eq!(
            editor.command_available(editor.command(id)),
            id != CommandId::CreateOffscreen
        );
        assert_eq!(id.spec().scope, CommandScope::Document);
        assert!(!id.spec().repeat);
    }
    editor.execute(EditorCommand::SelectObject(owner.clone()))?;
    for id in commands {
        assert!(editor.command_available(editor.command(id)));
    }
    let plan = editor.document().unwrap().plan_scene_object_creation(
        SceneObjectType::Offscreen,
        "Composite".into(),
        std::slice::from_ref(&owner),
    )?;
    editor.execute_scene_object_creation(editor.active_id().unwrap(), &plan)?;
    assert!(!editor.command_available(editor.command(CommandId::CreateOffscreen)));
    editor.execute(EditorCommand::Undo)?;
    let history = editor.document().unwrap().history_lengths();
    for _ in 0..16 {
        for id in commands {
            assert!(editor.command_available(editor.command(id)));
        }
    }
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    editor.execute(EditorCommand::SetObjectsLocked {
        objects: vec![owner.clone()],
        locked: true,
    })?;
    for id in commands {
        assert!(!editor.command_available(editor.command(id)));
    }
    editor.execute(EditorCommand::Undo)?;
    editor.set_workspace(LayoutTemplate::Animation)?;
    assert_eq!(editor.edit_target(), zipzi_editor_core::EditTarget::Setup);
    editor.resume_function(editor.active_id().unwrap())?;
    for id in commands {
        assert!(!editor.command_available(editor.command(id)));
    }
    editor.set_workspace(LayoutTemplate::Modeling)?;
    let saved = editor.command(CommandId::CreateMesh);
    editor.new_document()?;
    editor.enter_setup(editor.active_id().unwrap())?;
    assert!(editor.dispatch(saved).is_err());
    assert!(matches!(
        editor.dispatch(editor.command(CommandId::CreateMesh))?,
        CommandEffect::Host(_)
    ));
    Ok(())
}
#[test]
fn commands_check_targets_busy_state_and_workspace_availability() -> anyhow::Result<()> {
    let (doc, dir) = support::sample_document()?;
    let mut editor = crate::support::editor_from_document(doc);
    support::attach_viewports(&mut editor);
    assert!(!editor.can_bind_selected_mesh());
    assert!(editor.command_available(editor.command(CommandId::BoneWeightsTool)));
    for id in [CommandId::Assets, CommandId::SearchAssets] {
        assert!(editor.command_available(editor.command(id)));
    }
    editor.set_workspace(LayoutTemplate::Animation)?;
    assert!(editor.command_available(editor.command(CommandId::BoneWeightsTool)));
    for id in [CommandId::Assets, CommandId::SearchAssets] {
        assert!(editor.command_available(editor.command(id)));
    }
    editor.set_workspace(LayoutTemplate::Modeling)?;
    editor.execute(EditorCommand::SetObjectVisible {
        object: editor
            .document()
            .unwrap()
            .context()
            .selection
            .clone()
            .unwrap(),
        visible: false,
    })?;
    let undo = editor.command(CommandId::Undo);
    assert!(editor.command_available(undo));
    let original = editor.active_id().unwrap();
    editor.new_document()?;
    assert!(!editor.command_available(undo));
    assert!(editor.dispatch(undo).is_err());
    editor.activate(original)?;
    let task = editor.prepare_save(original, &dir.path().join("save"), false)?;
    for id in [
        CommandId::Undo,
        CommandId::Save,
        CommandId::ExportPsd,
        CommandId::GlueTool,
        CommandId::BoneWeightsTool,
        CommandId::LassoTool,
        CommandId::ZoomIn,
        CommandId::CreatePart,
        CommandId::CreateMesh,
        CommandId::CreateWarp,
        CommandId::CreateBone,
        CommandId::CreateOffscreen,
    ] {
        assert!(!editor.command_available(editor.command(id)));
    }
    assert!(editor.command_available(editor.command(CommandId::Open)));
    editor.new_document()?;
    assert!(editor.command_available(editor.command(CommandId::Save)));
    editor.finish_save(&mut task.run())?;
    Ok(())
}

#[test]
fn visibility_targets_the_clicked_layer_without_changing_selection() -> anyhow::Result<()> {
    let (doc, _dir) = support::sample_document_with_two_layers()?;
    let mut editor = crate::support::editor_from_document(doc);
    support::attach_viewports(&mut editor);
    let selected = editor.document().unwrap().selected_id().unwrap().to_owned();
    let second = editor
        .layers()
        .into_iter()
        .find(|layer| layer.name == "Second")
        .unwrap();

    editor.execute(EditorCommand::SetObjectVisible {
        object: zipzi_editor_core::ObjectRef::new(
            zipzi_editor_core::ObjectKind::Mesh,
            second.id.clone(),
        ),
        visible: false,
    })?;
    assert_eq!(
        editor.document().unwrap().selected_id(),
        Some(selected.as_str())
    );
    assert!(editor.selected_layer().unwrap().visible);
    assert!(
        !editor
            .layers()
            .into_iter()
            .find(|l| l.id == second.id)
            .unwrap()
            .visible
    );

    editor.execute(EditorCommand::Undo)?;
    assert!(
        editor
            .layers()
            .into_iter()
            .find(|l| l.id == second.id)
            .unwrap()
            .visible
    );
    Ok(())
}
#[test]
fn shortcut_override_is_atomic_and_allows_disjoint_contexts() -> anyhow::Result<()> {
    let normalize = |s: &str| Ok(s.to_lowercase());
    let defaults = ShortcutOverrides::default().resolve(
        &KeyboardPolicy::for_platform(ShortcutPlatform::Macos),
        normalize,
    )?;
    let overrides = ShortcutOverrides {
        preset: Default::default(),
        bindings: vec![
            ShortcutOverride {
                platform: None,
                command: CommandId::Open,
                keys: vec!["cmd-alt-o".into()],
            },
            ShortcutOverride {
                platform: None,
                command: CommandId::Save,
                keys: vec![],
            },
        ],
    };
    let resolved = overrides.resolve(
        &KeyboardPolicy::for_platform(ShortcutPlatform::Macos),
        normalize,
    )?;
    assert_eq!(
        resolved
            .iter()
            .filter(|b| b.command == CommandId::Open)
            .map(|b| b.key.as_str())
            .collect::<Vec<_>>(),
        ["alt-cmd-o"]
    );
    assert!(!resolved.iter().any(|b| b.command == CommandId::Save));
    assert_eq!(defaults.iter().filter(|b| b.key == "escape").count(), 2);
    let conflict = ShortcutOverrides {
        preset: Default::default(),
        bindings: vec![ShortcutOverride {
            platform: None,
            command: CommandId::Open,
            keys: vec!["cmd-s".into()],
        }],
    };
    assert!(
        conflict
            .resolve(
                &KeyboardPolicy::for_platform(ShortcutPlatform::Macos),
                normalize
            )
            .is_err()
    );
    assert!(
        ShortcutOverrides {
            preset: Default::default(),
            bindings: vec![ShortcutOverride {
                platform: None,
                command: CommandId::Open,
                keys: vec!["a".into()]
            }]
        }
        .resolve(
            &KeyboardPolicy::for_platform(ShortcutPlatform::Macos),
            normalize
        )
        .is_err()
    );
    assert!(
        ShortcutOverrides {
            preset: Default::default(),
            bindings: vec![ShortcutOverride {
                platform: None,
                command: CommandId::Open,
                keys: vec!["cmd-k cmd-o".into()]
            }]
        }
        .resolve(
            &KeyboardPolicy::for_platform(ShortcutPlatform::Macos),
            normalize
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn versioned_preferences_roundtrip_reject_corruption_and_unknown_commands() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = ConfigStore::new(dir.path());
    let config = ShortcutOverrides {
        preset: Default::default(),
        bindings: vec![ShortcutOverride {
            platform: None,
            command: CommandId::Open,
            keys: vec![],
        }],
    };
    store.write("keys.json", &config)?;
    assert!(
        store
            .read::<ShortcutOverrides>("keys.json")?
            .unwrap()
            .bindings[0]
            .keys
            .is_empty()
    );
    std::fs::write(
        dir.path().join("keys.json"),
        r#"{"version":1,"data":{"bindings":[{"command":"unknown","keys":[]}]}}"#,
    )?;
    assert!(store.read::<ShortcutOverrides>("keys.json").is_err());
    std::fs::write(
        dir.path().join("keys.json"),
        r#"{"version":2,"data":{"bindings":[]}}"#,
    )?;
    assert!(store.read::<ShortcutOverrides>("keys.json").is_err());
    std::fs::write(dir.path().join("keys.json"), "{")?;
    assert!(store.read::<ShortcutOverrides>("keys.json").is_err());
    store.write("keys.json", &ShortcutOverrides::default())?;
    assert!(
        store
            .read::<ShortcutOverrides>("keys.json")?
            .unwrap()
            .bindings
            .is_empty()
    );
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn tree_cache_revision_and_visibility_follow_edits_not_navigation() -> anyhow::Result<()> {
    fn visibility(nodes: &[TreeNode], id: &str) -> Option<bool> {
        nodes.iter().find_map(|node| {
            if node.id == id && node.kind == TreeNodeKind::Mesh {
                node.visible
            } else {
                visibility(&node.children, id)
            }
        })
    }
    let (doc, _dir) = support::sample_document_with_two_layers()?;
    let mut editor = crate::support::editor_from_document(doc);
    support::attach_viewports(&mut editor);
    let id = editor
        .layers()
        .into_iter()
        .find(|layer| layer.name == "Second")
        .unwrap()
        .id;
    let revision = editor.tree_revision();
    editor.execute(EditorCommand::Select(id.clone()))?;
    editor.zoom_by(0.1);
    editor.pan_by(ViewportPoint { x: 10., y: 10. });
    assert_eq!(editor.tree_revision(), revision);
    assert_eq!(editor.selected_layer_id(), Some(id.as_str()));
    editor.execute(EditorCommand::SetObjectVisible {
        object: zipzi_editor_core::ObjectRef::new(zipzi_editor_core::ObjectKind::Mesh, id.clone()),
        visible: false,
    })?;
    assert_ne!(editor.tree_revision(), revision);
    for tree in [editor.part_tree(), editor.deformer_tree()] {
        assert_eq!(visibility(&tree, &id), Some(false));
    }
    let hidden_revision = editor.tree_revision();
    editor.execute(EditorCommand::Undo)?;
    assert_ne!(editor.tree_revision(), hidden_revision);
    for tree in [editor.part_tree(), editor.deformer_tree()] {
        assert_eq!(visibility(&tree, &id), Some(true));
    }
    editor.execute(EditorCommand::Redo)?;
    for tree in [editor.part_tree(), editor.deformer_tree()] {
        assert_eq!(visibility(&tree, &id), Some(false));
    }
    Ok(())
}

#[test]
fn prefetched_authoring_state_keeps_context_guards_and_dispatch_revalidates() -> anyhow::Result<()>
{
    use zipzi_contract::authoring::CapabilityState as C;
    let mut doc = Document::new_blank()?;
    let plan = doc.plan_scene_object_creation(SceneObjectType::Part, "Owner".into(), &[])?;
    let owner = doc
        .execute_scene_object_creation(&plan)?
        .suggested_selection[0]
        .clone();
    let mut editor = support::editor_from_document(doc);
    editor.execute(EditorCommand::SelectObject(owner.clone()))?;
    let command = editor.command(CommandId::CreateMesh);
    let available = editor.authoring_command_capability(command.id);
    assert_eq!(available.as_ref().unwrap(), &C::Available);
    assert_eq!(
        editor.command_state_with_authoring_capability(command, &available),
        editor.command_state(command)
    );
    for capability in [
        Ok(C::Unavailable {
            code: "OBJECT_LOCKED",
        }),
        Ok(C::Unsupported {
            code: "NO_CHILD_COLLECTION",
        }),
        Err(anyhow::anyhow!("Creation context expired")),
    ] {
        let state = editor.command_state_with_authoring_capability(command, &capability);
        assert!(!state.enabled);
        assert_eq!(
            state.disabled_reason,
            Some(CommandDisabledReason::UnavailableInContext)
        );
    }
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.resume_function(editor.active_id().unwrap())?;
    assert_eq!(
        editor.command_state_with_authoring_capability(command, &available),
        editor.command_state(command)
    );
    assert!(
        !editor
            .command_state_with_authoring_capability(command, &available)
            .enabled
    );
    editor.set_workspace(LayoutTemplate::Modeling)?;
    editor.enter_setup(editor.active_id().unwrap())?;
    editor.execute(EditorCommand::SetObjectsLocked {
        objects: vec![owner],
        locked: true,
    })?;
    // A saved menu action must check the current capability again on dispatch.
    assert!(editor.dispatch(command).is_err());
    let locked = editor.authoring_command_capability(command.id);
    assert_eq!(
        editor.command_state_with_authoring_capability(command, &locked),
        editor.command_state(command)
    );
    editor.execute(EditorCommand::Undo)?;
    assert!(editor.command_available(command));
    editor.new_document()?;
    assert_eq!(
        editor.command_state_with_authoring_capability(command, &available),
        editor.command_state(command)
    );
    assert!(
        !editor
            .command_state_with_authoring_capability(command, &available)
            .enabled
    );
    Ok(())
}
#[test]
fn shortcuts_use_the_canonical_command_names() {
    use zipzi_editor_core::CommandId;
    for (command, name) in [
        (CommandId::ImportSpine, "file.import-spine"),
        (CommandId::ExportSpine, "file.export-spine"),
        (CommandId::FunctionEditor, "panel.function-editor"),
        (CommandId::PartsTree, "panel.parts-tree"),
        (CommandId::Assets, "panel.assets"),
        (CommandId::SearchAssets, "assets.search"),
    ] {
        assert_eq!(serde_json::to_value(command).unwrap(), name);
        assert_eq!(
            serde_json::from_value::<CommandId>(serde_json::json!(name)).unwrap(),
            command
        );
    }
}
