use super::{canvas::common::present_canvas, setup};
use crate::settings::Settings;
use gpui_kit::{
    Focusable, InputEvent as _, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
    component::WindowExt, test::TestWindowExt,
};
use zipzi_editor_core::{
    CommandId, ShortcutOverride, ShortcutOverrides, ShortcutPlatform, ShortcutPreset, ToolId,
};

#[gpui_kit::test]
fn setup_preview_shortcut_toggles_without_editing(cx: &mut TestAppContext) {
    use zipzi_editor_core::EditTarget;
    let h = setup(cx);
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        let history = h.document(cx).history_lengths();
        assert_eq!(h.editor(cx).edit_target(), EditTarget::Setup);
        for exit in ["t", "escape"] {
            w.press("t", cx);
            w.render_frame(cx);
            assert_eq!(h.editor(cx).edit_target(), EditTarget::SetupPreview);
            assert!(w.find("setup-preview-light").visible());
            w.press(exit, cx);
            w.render_frame(cx);
            assert_eq!(h.editor(cx).edit_target(), EditTarget::Setup);
            assert_eq!(h.document(cx).history_lengths(), history);
        }
    });
}

#[gpui_kit::test]
fn switch_shortcuts_from_settings_and_list_preview_cancel_and_apply(cx: &mut TestAppContext) {
    use ShortcutPreset::*;
    let h = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        let store = cx.global::<Settings>().store.clone();
        let history = h.document(cx).history_lengths();
        let layout = h.editor(cx).layout_id();
        w.press("secondary-,", cx);
        w.render_frame(cx);
        w.click("settings-shortcuts", cx);
        w.render_frame(cx);
        assert!(w.find("shortcut-picker").visible());
        w.click("Spine", cx);
        w.render_frame(cx);
        assert!(w.find("shortcut-SelectTool").label().unwrap().contains("→"));
        assert_eq!(h.editor(cx).shortcut_preset, Zipzi);
        w.click("shortcut-search", cx);
        w.input("K", cx);
        w.render_frame(cx);
        assert!(w.find("shortcut-ViewportKeySelection").visible());
        assert!(w.find("shortcut-TimelineKeySelection").visible());
        w.press("secondary-a", cx);
        w.input("IK", cx);
        w.render_frame(cx);
        assert!(w.find("shortcut-StartIk").visible());
        assert!(w.try_find("shortcut-BoneTranslate").is_none());
        w.press("secondary-a", cx);
        w.input("Shift+K", cx);
        w.render_frame(cx);
        assert!(w.find("shortcut-BoneKeyTransform").visible());
        w.click("shortcut-cancel", cx);
        w.render_frame(cx);
        assert!(!w.has_active_dialog(cx));
        assert!(
            store
                .read::<ShortcutOverrides>("keybindings.json")
                .unwrap()
                .is_none()
        );
        for (open, preset, translate, direct) in [
            ("secondary-shift-k", Spine, "v", "b"),
            ("secondary-shift-k", Live2D, "v", "a"),
            ("secondary-alt-shift-k", Zipzi, "t", "v"),
        ] {
            w.press(open, cx);
            w.render_frame(cx);
            w.click(preset.name(), cx);
            w.render_frame(cx);
            w.click("shortcut-apply", cx);
            w.render_frame(cx);
            assert!(!w.has_active_dialog(cx));
            assert_eq!(cx.global::<Settings>().shortcut_preset, preset);
            assert_eq!(h.editor(cx).shortcut_preset, preset);
            let saved = Settings::from_store(store.clone(), cx.keyboard_mapper().as_ref());
            assert_eq!(saved.shortcut_preset, preset);
            assert_eq!(h.editor(cx).layout_id(), layout);
            let binding = h.editor(cx).primary_viewport_binding().unwrap();
            let surface = h
                .view
                .read(cx)
                .viewport_surface(binding.viewport, cx)
                .unwrap();
            w.focus(&surface.read(cx).focus_handle(cx), cx);
            for key in [translate, "c", "x", "z"] {
                w.press(key, cx);
                assert_eq!(h.editor(cx).bone_transform(binding), None);
            }
            w.press(direct, cx);
            assert_eq!(h.editor(cx).bone_transform(binding), None);
            if preset == Spine {
                w.hover("canvas-body", cx);
                w.press("g", cx);
                assert_eq!(h.editor(cx).active_tool(), ToolId::BoneWeights);
                w.dispatch_event(
                    KeyDownEvent {
                        keystroke: Keystroke::parse("g").unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                assert!(h.view.read(cx).input_router.brush_size_key.get().is_some());
                assert_eq!(h.editor(cx).active_tool(), ToolId::BoneWeights);
                w.dispatch_event(
                    KeyUpEvent {
                        keystroke: Keystroke::parse("g").unwrap(),
                    }
                    .to_platform_input(),
                    cx,
                );
                assert!(h.view.read(cx).input_router.brush_size_key.get().is_none());
                w.press("b", cx);
            }
        }
        assert_eq!(h.document(cx).history_lengths(), history);
    });
}

#[gpui_kit::test]
fn shortcut_preview_preserves_personal_bindings_and_rejects_external_changes(
    cx: &mut TestAppContext,
) {
    let h = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let original = ShortcutOverrides {
        preset: ShortcutPreset::Zipzi,
        bindings: vec![
            ShortcutOverride {
                command: CommandId::CreateBone,
                keys: vec!["y".into()],
                platform: None,
            },
            ShortcutOverride {
                command: CommandId::StartIk,
                keys: vec![],
                platform: Some(ShortcutPlatform::Windows),
            },
        ],
    };
    h.in_window(cx, |w, cx| {
        let store = cx.global::<Settings>().store.clone();
        store.write("keybindings.json", &original).unwrap();
        crate::keybindings::reload(cx);
        w.press("secondary-shift-k", cx);
        w.render_frame(cx);
        w.click("Spine", cx);
        w.render_frame(cx);
        assert!(w.find("shortcut-conflicts").visible());
        w.click("shortcut-apply", cx);
        w.render_frame(cx);
        let applied = store
            .read::<ShortcutOverrides>("keybindings.json")
            .unwrap()
            .unwrap();
        assert_eq!(applied.bindings, original.bindings);
        assert_eq!(applied.preset, ShortcutPreset::Spine);
        assert!(
            cx.global::<Settings>()
                .bindings
                .iter()
                .any(|b| b.command == CommandId::CreateBone && b.key == "y")
        );
        assert!(
            !cx.global::<Settings>()
                .bindings
                .iter()
                .any(|b| b.command == CommandId::BrushSelectTool)
        );
        w.press("secondary-shift-k", cx);
        w.render_frame(cx);
        w.click("Live2D", cx);
        w.render_frame(cx);
        store.write("keybindings.json", &original).unwrap();
        w.click("shortcut-apply", cx);
        w.render_frame(cx);
        assert!(w.find("shortcut-error").visible());
        assert_eq!(
            store
                .read::<ShortcutOverrides>("keybindings.json")
                .unwrap()
                .unwrap(),
            original
        );
        assert_eq!(h.editor(cx).shortcut_preset, ShortcutPreset::Spine);
        w.click("shortcut-cancel", cx);
        w.render_frame(cx);
        std::fs::write(store.root().join("keybindings.json"), "{").unwrap();
        w.press("secondary-shift-k", cx);
        w.render_frame(cx);
        assert!(w.find("shortcut-error").visible());
        assert_eq!(w.find("shortcut-apply").disabled(), Some(true));
        assert_eq!(
            std::fs::read_to_string(store.root().join("keybindings.json")).unwrap(),
            "{"
        );
        w.click("shortcut-cancel", cx);
        w.render_frame(cx);
        h.view.update(cx, |view, cx| {
            view.run_command(CommandId::ResetShortcuts, w, cx)
        });
        assert_eq!(h.editor(cx).shortcut_preset, ShortcutPreset::Zipzi);
        assert_eq!(
            store
                .read::<ShortcutOverrides>("keybindings.json")
                .unwrap()
                .unwrap(),
            ShortcutOverrides::default()
        );
    });
}

pub(super) fn set_keys(cx: &mut gpui_kit::App, command: CommandId, keys: &[&str]) {
    install_bindings(
        cx,
        vec![ShortcutOverride {
            command,
            platform: None,
            keys: keys.iter().map(|&k| k.into()).collect(),
        }],
    );
}

pub(super) fn bind_bone_transforms(cx: &mut gpui_kit::App) {
    use CommandId::*;
    let bindings = [
        (BoneTranslate, "t"),
        (BoneRotate, "c"),
        (BoneScale, "x"),
        (BoneShear, "z"),
    ]
    .into_iter()
    .map(|(command, key)| ShortcutOverride {
        command,
        platform: None,
        keys: vec![key.into()],
    })
    .collect();
    install_bindings(cx, bindings);
}

fn install_bindings(cx: &mut gpui_kit::App, bindings: Vec<ShortcutOverride>) {
    let config = ShortcutOverrides {
        bindings,
        ..Default::default()
    };
    cx.global::<Settings>()
        .store
        .write("keybindings.json", &config)
        .unwrap();
    crate::keybindings::reload(cx);
}

pub(super) fn ignored_key_presses(w: &mut gpui_kit::Window, cx: &mut gpui_kit::App, key: &str) {
    for (is_held, prefer_character_input) in [(true, false), (false, true)] {
        w.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse_with_os(key, crate::settings::keyboard_os()).unwrap(),
                is_held,
                prefer_character_input,
            }
            .to_platform_input(),
            cx,
        );
        w.dispatch_event(
            KeyUpEvent {
                keystroke: Keystroke::parse_with_os(key, crate::settings::keyboard_os()).unwrap(),
            }
            .to_platform_input(),
            cx,
        );
    }
}

#[gpui_kit::test]
fn shortcut_list_searches_fixed_gestures_hold_triggers_and_remapped_selection(
    cx: &mut TestAppContext,
) {
    let h = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    h.in_window(cx, |w, cx| {
        set_keys(cx, CommandId::TimelineKeySelection, &["alt-k"]);
        w.press("secondary-shift-k", cx);
        w.render_frame(cx);
        w.click("Spine", cx);
        w.render_frame(cx);
        w.click("shortcut-search", cx);
        for (query, row) in [
            ("shift+left", "local-NudgeShift"),
            ("shift+f10", "local-ContextMenu"),
            ("enter", "local-ConfirmBones"),
            ("alt+k", "TimelineKeySelection"),
        ] {
            w.press("secondary-a", cx);
            w.input(query, cx);
            w.render_frame(cx);
            assert!(w.find(format!("shortcut-{row}")).visible(), "{query}");
            assert!(w.try_find("shortcut-ViewportKeySelection").is_none());
        }
        w.press("secondary-a", cx);
        w.input(&crate::keybindings::HoldShortcut::Weights.label(), cx);
        w.render_frame(cx);
        let label = w.find("shortcut-hold-Weights").label().unwrap().to_string();
        assert!(
            label.contains("→") && label.contains('Y') && label.contains('G'),
            "{label}"
        );
        w.click("shortcut-cancel", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).shortcut_preset, ShortcutPreset::Zipzi);
    });
}

#[gpui_kit::test]
fn invalid_local_binding_explains_the_conflict_and_preserves_the_last_map(cx: &mut TestAppContext) {
    let h = setup(cx);
    h.in_window(cx, |w, cx| {
        use crate::keybindings::{display_binding, with_shortcut};
        use CommandId::{TimelineKeySelection, ViewportKeySelection};
        set_keys(cx, TimelineKeySelection, &["alt-k"]);
        let hint = with_shortcut(TimelineKeySelection, "Add", cx);
        assert_eq!(hint, format!("Add  {}", display_binding("alt-k")));
        set_keys(cx, ViewportKeySelection, &["shift-left"]);
        assert_eq!(with_shortcut(TimelineKeySelection, "Add", cx), hint);
        let message = cx.global::<Settings>().notices.join(" ");
        assert!(
            message.contains(&display_binding("shift-left")),
            "{message}"
        );
        assert!(
            message.contains(rust_i18n::t!(ViewportKeySelection.spec().label).as_ref()),
            "{message}"
        );
        assert!(message.contains("keybindings.json"), "{message}");
        w.press("secondary-shift-k", cx);
        w.render_frame(cx);
        assert!(w.find("shortcut-error").visible());
        assert_eq!(w.find("shortcut-apply").disabled(), Some(true));
        w.click("shortcut-cancel", cx);
        w.render_frame(cx);
        set_keys(cx, TimelineKeySelection, &[]);
        assert_eq!(with_shortcut(TimelineKeySelection, "Add", cx), "Add");
        assert_eq!(with_shortcut(ViewportKeySelection, "Add", cx), "Add  K");
    });
}

#[gpui_kit::test]
fn toolbar_hints_follow_keying_and_unmodified_brush_bindings(cx: &mut TestAppContext) {
    use crate::keybindings::{display_binding, tool_hint};
    use zipzi_editor_core::{CommandId::*, EditTarget::*};
    let _h = setup(cx);
    cx.update(|cx| {
        set_keys(cx, ViewportKeySelection, &["alt-k"]);
        let motion = tool_hint(BoneRotate, Motion, "Rotate".into(), cx);
        assert!(
            motion.contains(&display_binding("alt-k"))
                && motion.contains(&display_binding("shift-k")),
            "{motion}"
        );
        let character = tool_hint(BoneRotate, Character, "Rotate".into(), cx);
        assert!(
            character.contains(&display_binding("alt-k"))
                && !character.contains(&display_binding("shift-k"))
        );
        let setup = tool_hint(BoneRotate, Setup, "Rotate".into(), cx);
        assert!(!setup.contains(&display_binding("alt-k")));
        set_keys(cx, BrushSelectTool, &["alt-b", "y"]);
        let weights = tool_hint(BoneWeightsTool, Setup, "Weights".into(), cx);
        assert!(
            weights.contains(&display_binding("y")) && !weights.contains(&display_binding("alt-b")),
            "{weights}"
        );
        set_keys(cx, DeleteObject, &["alt-delete"]);
        let mesh = tool_hint(ManualMesh, Setup, "Mesh".into(), cx);
        assert!(
            mesh.contains(&display_binding("alt-delete"))
                && !mesh.contains(&display_binding("backspace")),
            "{mesh}"
        );
        set_keys(cx, DeleteObject, &[]);
        assert!(
            !tool_hint(ManualMesh, Setup, "Mesh".into(), cx)
                .contains(&display_binding("alt-delete"))
        );
    });
}
