use zipzi_editor_core::*;

fn resolve(
    platform: ShortcutPlatform,
    bindings: Vec<ShortcutOverride>,
) -> anyhow::Result<Vec<EffectiveBinding>> {
    ShortcutOverrides {
        bindings,
        ..Default::default()
    }
    .resolve(&KeyboardPolicy::for_platform(platform), |key| {
        Ok(key.to_lowercase())
    })
}

fn keys(bindings: &[EffectiveBinding], command: CommandId) -> Vec<&str> {
    bindings
        .iter()
        .filter(|binding| binding.command == command)
        .map(|binding| binding.key.as_str())
        .collect()
}

fn binding(
    command: CommandId,
    platform: Option<ShortcutPlatform>,
    keys: &[&str],
) -> ShortcutOverride {
    ShortcutOverride {
        command,
        platform,
        keys: keys.iter().map(|key| (*key).into()).collect(),
    }
}

#[test]
fn scene_creation_bindings_have_stable_ids_and_can_be_configured_without_defaults()
-> anyhow::Result<()> {
    for (id, key) in [
        (CommandId::CreatePart, "scene.create-part"),
        (CommandId::CreateMesh, "scene.create-mesh"),
        (CommandId::CreateWarp, "scene.create-warp"),
        (CommandId::CreateRotation, "scene.create-rotation"),
        (CommandId::CreateBone, "scene.create-bone"),
        (CommandId::CreateOffscreen, "scene.create-offscreen"),
        (CommandId::CreateDeformationMesh, "deformation.create-mesh"),
        (CommandId::CreateDeformationWarp, "deformation.create-warp"),
        (
            CommandId::CreateDeformationRotation,
            "deformation.create-rotation",
        ),
    ] {
        assert_eq!(serde_json::from_value::<CommandId>(key.into())?, id);
        assert_eq!(serde_json::to_value(id)?, key);
        assert!(keys(&resolve(ShortcutPlatform::Macos, vec![])?, id).is_empty());
        assert_eq!(
            keys(
                &resolve(
                    ShortcutPlatform::Macos,
                    vec![binding(id, None, &["ctrl-alt-n"])]
                )?,
                id
            ),
            ["ctrl-alt-n"]
        );
        assert!(
            resolve(
                ShortcutPlatform::Macos,
                vec![binding(id, None, &["secondary-s"])]
            )
            .is_err()
        );
    }
    Ok(())
}

#[test]
fn palette_bindings_are_configurable_and_conflict_with_document_commands() -> anyhow::Result<()> {
    let defaults = resolve(ShortcutPlatform::Macos, vec![])?;
    assert_eq!(keys(&defaults, CommandId::PaletteMoveUp), ["alt-up"]);
    let configured = resolve(
        ShortcutPlatform::Macos,
        vec![binding(CommandId::PaletteMoveUp, None, &["alt-k"])],
    )?;
    assert_eq!(keys(&configured, CommandId::PaletteMoveUp), ["alt-k"]);
    assert!(
        resolve(
            ShortcutPlatform::Macos,
            vec![binding(CommandId::PaletteMoveUp, None, &["secondary-z"])]
        )
        .is_err()
    );
    assert!(CommandScope::Palette.overlaps(CommandScope::Document));
    assert!(!CommandScope::Palette.overlaps(CommandScope::Timeline));
    assert!(!CommandScope::Palette.overlaps(CommandScope::Property));
    Ok(())
}

#[test]
fn platform_defaults_expand_before_the_host_mapper_and_preserve_real_control() -> anyhow::Result<()>
{
    for platform in [
        ShortcutPlatform::Macos,
        ShortcutPlatform::Windows,
        ShortcutPlatform::Linux,
    ] {
        let bindings = resolve(platform, vec![])?;
        let mac = platform == ShortcutPlatform::Macos;
        assert_eq!(
            keys(&bindings, CommandId::Save),
            [if mac { "cmd-s" } else { "ctrl-s" }]
        );
        assert_eq!(
            keys(&bindings, CommandId::Undo),
            [if mac { "cmd-z" } else { "ctrl-z" }]
        );
        assert_eq!(
            keys(&bindings, CommandId::TimelineCopy),
            [if mac { "cmd-c" } else { "ctrl-c" }]
        );
        assert_eq!(keys(&bindings, CommandId::Next), ["ctrl-tab"]);
        assert_eq!(keys(&bindings, CommandId::Previous), ["ctrl-shift-tab"]);
        assert_eq!(keys(&bindings, CommandId::PlayPause), ["space"]);
        assert_eq!(
            keys(&bindings, CommandId::ZoomOut),
            [if mac { "cmd--" } else { "ctrl--" }]
        );
        assert_eq!(
            keys(&bindings, CommandId::Redo).contains(&"ctrl-y"),
            platform == ShortcutPlatform::Windows
        );
    }
    Ok(())
}

#[test]
fn platform_overrides_win_over_common_overrides_and_empty_lists_unbind() -> anyhow::Result<()> {
    use CommandId::*;
    use ShortcutPlatform::*;
    let overrides = vec![
        binding(Open, None, &["secondary-alt-o"]),
        binding(Open, Some(Windows), &["secondary-shift-o"]),
        binding(Open, Some(Linux), &[]),
        binding(Redo, Some(Windows), &[]),
    ];
    assert_eq!(
        keys(&resolve(Macos, overrides.clone())?, Open),
        ["alt-cmd-o"]
    );
    let windows = resolve(Windows, overrides.clone())?;
    assert_eq!(keys(&windows, Open), ["ctrl-shift-o"]);
    assert!(keys(&windows, Redo).is_empty());
    assert!(keys(&resolve(Linux, overrides)?, Open).is_empty());
    // A common override also replaces all platform defaults, including Ctrl+Y.
    assert_eq!(
        keys(
            &resolve(Windows, vec![binding(Redo, None, &["secondary-alt-z"])])?,
            Redo
        ),
        ["ctrl-alt-z"]
    );
    Ok(())
}

#[test]
fn equivalent_semantic_and_platform_modifiers_conflict() -> anyhow::Result<()> {
    use ShortcutPlatform::*;
    for (platform, alias) in [
        (Macos, "cmd-s"),
        (Macos, "super-s"),
        (Macos, "win-s"),
        (Windows, "ctrl-s"),
        (Linux, "ctrl-s"),
    ] {
        assert!(resolve(platform, vec![binding(CommandId::Open, None, &[alias])]).is_err());
        assert!(
            resolve(
                platform,
                vec![binding(CommandId::Save, None, &["secondary-s", alias])]
            )
            .is_err()
        );
    }
    // A platform key remains distinct from Control outside macOS.
    assert_eq!(
        keys(
            &resolve(Windows, vec![binding(CommandId::Open, None, &["cmd-s"])])?,
            CommandId::Open
        ),
        ["cmd-s"]
    );
    Ok(())
}

#[test]
fn reserved_system_keys_and_text_protection_follow_the_selected_platform() -> anyhow::Result<()> {
    use ShortcutPlatform::*;
    for (platform, key) in [
        (Macos, "cmd-h"),
        (Macos, "alt-super-h"),
        (Macos, "cmd-m"),
        (Windows, "alt-f4"),
        (Linux, "super-l"),
    ] {
        assert!(resolve(platform, vec![binding(CommandId::Open, None, &[key])]).is_err());
    }
    for platform in [Macos, Windows, Linux] {
        for key in ["secondary-c", "secondary-z", "secondary-a", "a"] {
            assert!(resolve(platform, vec![binding(CommandId::Open, None, &[key])]).is_err());
        }
    }
    assert!(resolve(Macos, vec![binding(CommandId::Open, None, &["ctrl-a"])]).is_err());
    assert!(resolve(Windows, vec![binding(CommandId::Open, None, &["cmd-h"])]).is_ok());
    Ok(())
}

#[test]
fn timeline_and_viewport_bindings_are_disjoint_but_document_bindings_overlap() -> anyhow::Result<()>
{
    use CommandId::*;
    use ShortcutPlatform::*;
    let bindings = resolve(Macos, vec![binding(TimelineCopy, None, &["v"])])?;
    assert_eq!(keys(&bindings, SelectTool), ["v"]);
    assert_eq!(keys(&bindings, TimelineCopy), ["v"]);
    assert!(
        resolve(
            Macos,
            vec![
                binding(TimelineCopy, None, &["v"]),
                binding(Undo, None, &["v"])
            ]
        )
        .is_err()
    );
    assert!(resolve(Macos, vec![binding(TimelineCopy, None, &["left"])]).is_err());
    assert!(resolve(Macos, vec![binding(Open, None, &["secondary-c"])]).is_err());
    Ok(())
}

#[test]
fn duplicate_overrides_are_rejected_per_platform_and_config_keeps_semantic_keys()
-> anyhow::Result<()> {
    use CommandId::*;
    use ShortcutPlatform::*;
    assert!(
        resolve(
            Macos,
            vec![binding(Open, None, &[]), binding(Open, None, &[])]
        )
        .is_err()
    );
    assert!(
        resolve(
            Macos,
            vec![
                binding(Open, Some(Windows), &[]),
                binding(Open, Some(Windows), &[])
            ]
        )
        .is_err()
    );
    let config = ShortcutOverrides {
        preset: Default::default(),
        bindings: vec![binding(Open, Some(Windows), &["secondary-alt-o"])],
    };
    let json = serde_json::to_string(&config)?;
    assert!(json.contains("secondary-alt-o"));
    assert!(json.contains("windows"));
    let restored: ShortcutOverrides = serde_json::from_str(&json)?;
    restored.resolve(&KeyboardPolicy::for_platform(Windows), |key| {
        assert!(!key.contains("secondary"));
        Ok(key.into())
    })?;
    assert_eq!(restored.bindings[0].keys, ["secondary-alt-o"]);
    Ok(())
}

#[test]
fn object_deletion_shortcuts_are_configurable_and_disjoint_from_timeline() -> anyhow::Result<()> {
    for platform in [ShortcutPlatform::Macos, ShortcutPlatform::Windows] {
        let defaults = resolve(platform, vec![])?;
        assert_eq!(
            keys(&defaults, CommandId::DeleteObject),
            ["backspace", "delete"]
        );
        assert_eq!(
            keys(&defaults, CommandId::TimelineDelete),
            ["backspace", "delete"]
        );
        assert!(keys(&defaults, CommandId::ManualRemoveSelection).is_empty());
        let custom = resolve(
            platform,
            vec![binding(CommandId::DeleteObject, None, &["alt-d"])],
        )?;
        assert_eq!(keys(&custom, CommandId::DeleteObject), ["alt-d"]);
    }
    assert_eq!(
        serde_json::to_value(CommandId::DeleteObject)?,
        "edit.delete-object"
    );
    assert!(
        resolve(
            ShortcutPlatform::Macos,
            vec![binding(CommandId::DeleteObject, None, &["secondary-s"])]
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn rotation_creation_loads_saved_shortcut_preferences() -> anyhow::Result<()> {
    let saved: ShortcutOverrides = serde_json::from_value(serde_json::json!({"bindings":[
        {"command":"deformation.create-rotation","keys":["r"]},
        {"command":"scene.create-rotation","keys":["shift-r"]},
        {"command":"scene.create-warp","keys":["w"]}
    ]}))?;
    assert_eq!(saved.bindings.len(), 3);
    for (binding, (command, key)) in saved.bindings.iter().zip([
        (CommandId::CreateDeformationRotation, "r"),
        (CommandId::CreateRotation, "shift-r"),
        (CommandId::CreateWarp, "w"),
    ]) {
        assert_eq!(binding.command, command);
        assert_eq!(binding.keys, [key]);
    }
    Ok(())
}

#[test]
fn bone_transform_presets_resolve_on_both_platforms() -> anyhow::Result<()> {
    use CommandId::*;
    let store = ConfigStore::new(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/plans/shortcuts"),
    );
    for platform in [ShortcutPlatform::Macos, ShortcutPlatform::Windows] {
        for (file, direct, translate, key, fine, snap) in [
            ("zipzi.json", "v", "t", "shift-k", false, 15.),
            ("spine.json", "b", "v", "l", true, 15.),
            ("live2d.json", "a", "v", "shift-k", false, 45.),
        ] {
            let overrides = store.read::<ShortcutOverrides>(file)?.unwrap();
            let map = overrides.resolve(&KeyboardPolicy::for_platform(platform), |k| {
                Ok(k.to_lowercase())
            })?;
            for (command, key) in [
                (SelectTool, direct),
                (BoneTranslate, translate),
                (BoneScale, "x"),
                (BoneRotate, "c"),
                (BoneShear, "z"),
                (BoneKeyTransform, key),
            ] {
                assert_eq!(keys(&map, command), [key]);
                assert!(!command.spec().repeat);
            }
            let style = overrides.preset;
            assert_eq!(style.nudge_step(fine, !fine), 0.1);
            assert_eq!(style.nudge_step(!fine, fine), 10.);
            assert_eq!(style.nudge_step(true, true), 0.1);
            assert_eq!(style.rotation_snap(), snap);
        }
    }
    Ok(())
}

#[test]
fn custom_shortcuts_preempt_only_unassigned_new_bone_defaults() -> anyhow::Result<()> {
    let mut config = ShortcutOverrides {
        bindings: vec![binding(CommandId::DrawBoneChain, None, &["c"])],
        ..Default::default()
    };
    let policy = KeyboardPolicy::for_platform(ShortcutPlatform::Macos);
    let mut notices = vec![];
    let map = config.resolve_with_notices(&policy, |s| Ok(s.into()), &mut notices)?;
    assert_eq!(keys(&map, CommandId::DrawBoneChain), ["c"]);
    assert!(keys(&map, CommandId::BoneRotate).is_empty());
    assert_eq!(keys(&map, CommandId::BoneTranslate), ["t"]);
    assert_eq!(notices.len(), 1);
    config
        .bindings
        .push(binding(CommandId::BoneRotate, None, &["c"]));
    assert!(config.resolve(&policy, |s| Ok(s.into())).is_err());
    Ok(())
}

#[test]
fn presets_switch_complete_tool_and_timeline_groups_with_platform_primary_keys()
-> anyhow::Result<()> {
    use CommandId::*;
    use ShortcutPreset::*;
    for (platform, primary) in [
        (ShortcutPlatform::Macos, "cmd"),
        (ShortcutPlatform::Windows, "ctrl"),
    ] {
        for preset in ShortcutPreset::ALL {
            let map = ShortcutOverrides {
                preset,
                bindings: vec![],
            }
            .resolve(&KeyboardPolicy::for_platform(platform), |key| {
                Ok(key.to_owned())
            })?;
            let spine = preset == Spine;
            let live = preset == Live2D;
            for (command, key) in [
                (DrawBoneChain, "n"),
                (StartIk, "i"),
                (BoneWeightsTool, if spine { "g" } else { "shift-b" }),
                (GlueTool, if spine { "j" } else { "g" }),
                (BrushSelectTool, if spine { "y" } else { "b" }),
                (LassoTool, if spine { "shift-l" } else { "l" }),
                (ToggleBones, "shift-h"),
                (ToggleDeformers, "shift-w"),
                (BoneTree, "f6"),
                (Properties, "f7"),
                (Constraints, "f8"),
                (FunctionEditor, "f9"),
            ] {
                assert_eq!(keys(&map, command), [key], "{preset:?} {command:?}");
            }
            assert_eq!(
                keys(&map, SetBoneParent),
                if live { vec![] } else { vec!["p"] }
            );
            for (command, suffix) in [
                (FitView, if live { "0" } else { "shift-0" }),
                (ResetView, if live { "shift-0" } else { "0" }),
                (SearchAssets, "k"),
                (Settings, ","),
                (ManualMesh, "e"),
                (DuplicateObjects, "j"),
                (PaletteMoveTo, "shift-j"),
                (GlueBind, "g"),
                (GlueUnbind, "shift-g"),
            ] {
                assert_eq!(
                    keys(&map, command),
                    [format!("{primary}-{suffix}")],
                    "{preset:?} {command:?}"
                );
            }
            assert_eq!(
                keys(&map, ToggleViewportIsolation),
                if live { vec!["s", "/"] } else { vec!["/"] }
            );
            assert_eq!(
                keys(&map, PlayPause),
                if spine {
                    vec!["space", "d"]
                } else {
                    vec!["space"]
                }
            );
            for (id, alias) in [
                (TimelinePreviousFrame, "f"),
                (TimelineNextFrame, "r"),
                (TimelinePreviousKey, "s"),
                (TimelineNextKey, "w"),
                (TimelineStart, "q"),
            ] {
                assert_eq!(keys(&map, id).get(1).copied(), spine.then_some(alias));
            }
        }
    }
    assert_eq!(serde_json::to_value(SetBoneParent)?, "bone.set-parent");
    assert_eq!(serde_json::to_value(StartIk)?, "constraint.start-ik");
    Ok(())
}

#[test]
fn presets_preserve_platform_overrides_unbindings_and_partial_conflicts() -> anyhow::Result<()> {
    use CommandId::*;
    use ShortcutPlatform::*;
    let mut config = ShortcutOverrides {
        preset: ShortcutPreset::Spine,
        bindings: vec![
            binding(CreateBone, None, &["p", "g", "d"]),
            binding(CreateBone, Some(Windows), &["i"]),
            binding(BoneScale, None, &[]),
        ],
    };
    let mut conflicts = vec![];
    let map = config.resolve_with_notices(
        &KeyboardPolicy::for_platform(Macos),
        |key| Ok(key.into()),
        &mut conflicts,
    )?;
    assert_eq!(keys(&map, CreateBone), ["p", "g", "d"]);
    assert_eq!(keys(&map, PlayPause), ["space"]);
    assert!(keys(&map, BoneWeightsTool).is_empty());
    assert!(keys(&map, BoneScale).is_empty());
    assert!(keys(&map, SetBoneParent).is_empty());
    assert_eq!(conflicts.len(), 3);
    assert!(conflicts.iter().all(|c| c.kept == CreateBone));
    for preset in ShortcutPreset::ALL {
        config.preset = preset;
        conflicts.clear();
        let map = config.resolve_with_notices(
            &KeyboardPolicy::for_platform(Windows),
            |key| Ok(key.into()),
            &mut conflicts,
        )?;
        assert_eq!(keys(&map, CreateBone), ["i"]);
        assert!(keys(&map, StartIk).is_empty());
        assert!(keys(&map, BoneScale).is_empty());
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].skipped, StartIk);
        assert_eq!(conflicts[0].key, "i");
    }
    Ok(())
}

#[test]
fn selection_key_commands_share_defaults_but_accept_independent_overrides() -> anyhow::Result<()> {
    use CommandId::*;
    for (command, name) in [
        (ViewportKeySelection, "view.key-selection"),
        (TimelineKeySelection, "timeline.key-selection"),
    ] {
        assert_eq!(serde_json::to_value(command)?, name);
        assert!(!command.spec().repeat);
    }
    for platform in [ShortcutPlatform::Macos, ShortcutPlatform::Windows] {
        let policy = KeyboardPolicy::for_platform(platform);
        for preset in ShortcutPreset::ALL {
            let defaults = ShortcutOverrides {
                preset,
                bindings: vec![],
            }
            .resolve(&policy, |k| Ok(k.into()))?;
            for command in [ViewportKeySelection, TimelineKeySelection] {
                assert_eq!(keys(&defaults, command), ["k"]);
            }
            let mut notices = vec![];
            let custom = ShortcutOverrides {
                preset,
                bindings: vec![binding(SelectTool, None, &["k"])],
            }
            .resolve_with_notices(&policy, |k| Ok(k.into()), &mut notices)?;
            assert!(keys(&custom, ViewportKeySelection).is_empty());
            assert_eq!(keys(&custom, TimelineKeySelection), ["k"]);
            assert!(
                notices
                    .iter()
                    .any(|n| n.kept == SelectTool && n.skipped == ViewportKeySelection)
            );
        }
        let configured = resolve(
            platform,
            vec![
                binding(ViewportKeySelection, None, &["alt-k"]),
                binding(TimelineKeySelection, None, &["alt-k", "ctrl-alt-k"]),
                binding(ViewportKeySelection, Some(ShortcutPlatform::Windows), &[]),
            ],
        )?;
        assert_eq!(
            keys(&configured, ViewportKeySelection).is_empty(),
            platform == ShortcutPlatform::Windows
        );
        assert_eq!(
            keys(&configured, TimelineKeySelection),
            ["alt-k", "ctrl-alt-k"]
        );
        let conflict = resolve(
            platform,
            vec![
                binding(SelectTool, None, &["k"]),
                binding(ViewportKeySelection, None, &["k"]),
            ],
        )
        .unwrap_err();
        assert!(matches!(
            conflict.downcast_ref::<ShortcutCollision>(),
            Some(ShortcutCollision::Commands { .. })
        ));
    }
    Ok(())
}

#[test]
fn local_keys_protect_only_competing_scopes_and_keep_context_exceptions() -> anyhow::Result<()> {
    use CommandId::*;
    use LocalShortcut::*;
    for platform in [ShortcutPlatform::Macos, ShortcutPlatform::Windows] {
        for (command, key, expected) in [
            (ViewportKeySelection, "left", Nudge),
            (BoneRotate, "shift-right", NudgeShift),
            (StartIk, "alt-down", NudgeAlt),
            (CreatePart, "alt-shift-up", NudgeBoth),
            (SetBoneParent, "space", ConfirmBones),
            (TimelineKeySelection, "enter", FinishPath),
            (TimelineKeySelection, "escape", Cancel),
            (PaletteMoveUp, "home", TreeNavigation),
            (BoneTranslate, "shift-end", TreeExtend),
            (ViewportKeySelection, "shift-f10", ContextMenu),
        ] {
            let error = resolve(
                platform,
                vec![
                    binding(PlayPause, None, &[]),
                    binding(CancelGesture, None, &[]),
                    binding(command, None, &[key]),
                ],
            )
            .unwrap_err();
            assert_eq!(
                error.downcast_ref::<ShortcutCollision>(),
                Some(&ShortcutCollision::Local {
                    command,
                    key: key.into(),
                    local: expected
                })
            );
        }
        let defaults = resolve(
            platform,
            vec![binding(TimelineKeySelection, None, &["alt-up"])],
        )?;
        assert_eq!(keys(&defaults, TimelineKeySelection), ["alt-up"]);
        assert_eq!(keys(&defaults, PaletteMoveUp), ["alt-up"]);
        assert_eq!(keys(&defaults, PlayPause), ["space"]);
        assert_eq!(keys(&defaults, CancelGesture), ["escape"]);
        assert_eq!(keys(&defaults, CommitProperty), ["enter"]);
        assert_eq!(keys(&defaults, CancelProperty), ["escape"]);
    }
    Ok(())
}
