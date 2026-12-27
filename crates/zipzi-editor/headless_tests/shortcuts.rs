use super::{canvas::common::present_canvas, setup};
use crate::settings::Settings;
use gpui_kit::{
    Focusable, InputEvent as _, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
    component::WindowExt, test::TestWindowExt,
};
use zipzi_editor_core::{
    BoneTransform, CommandId, ShortcutOverride, ShortcutOverrides, ShortcutPlatform,
    ShortcutPreset, ToolId,
};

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
        assert!(
            w.find("shortcut-BoneTranslate")
                .label()
                .unwrap()
                .contains("→")
        );
        assert_eq!(h.editor(cx).shortcut_preset, Zipzi);
        w.click("shortcut-search", cx);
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
            w.press(translate, cx);
            assert_eq!(
                h.editor(cx).bone_transform(binding),
                Some(BoneTransform::Translate)
            );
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
