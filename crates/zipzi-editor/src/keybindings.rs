//! Editor shortcut installation, scope matching, and repeat handling.
use super::*;
use crate::actions::RunCommand;
#[cfg(target_os = "macos")]
use crate::actions::{Hide, HideOthers, Minimize};
use gpui_kit::component::WindowExt;
use gpui_kit::component::kbd::Kbd;
use zipzi_editor_core::{COMMANDS, CommandScope};

struct KitBindings(Vec<KeyBinding>);
impl Global for KitBindings {}
fn scope(scope: CommandScope) -> &'static str {
    match scope {
        CommandScope::Property => "(ZipziEditor > Input) && !ZipziModal && !(List > Input)",
        CommandScope::Palette => "(ZipziEditor > ZipziPalette) && !Input && !ZipziModal",
        _ => "ZipziShortcutDisplay",
    }
}
fn install(cx: &mut App) {
    // Keep action bindings for native accelerators/help. Window routing resolves
    // business keys once from hover/capture and receives the real repeat flag.
    // Properties and palette commands use GPUI's focused control keymap.
    let bindings = cx
        .global::<settings::Settings>()
        .bindings
        .iter()
        .map(|binding| {
            KeyBinding::load(
                &binding.key,
                Box::new(RunCommand::new(binding.command)),
                Some(
                    KeyBindingContextPredicate::parse(scope(binding.command.spec().scope))
                        .unwrap()
                        .into(),
                ),
                false,
                None,
                cx,
            )
            .expect("validated binding")
        })
        .collect::<Vec<_>>();
    cx.bind_keys(bindings);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-m", Minimize, Some("ZipziEditor")),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
    ]);
}
pub(super) fn init(cx: &mut App) {
    let defaults = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(KitBindings(defaults));
    install(cx);
}

pub(super) fn reset(cx: &mut App) -> anyhow::Result<()> {
    let store = cx.global::<settings::Settings>().store.clone();
    store.write(
        "keybindings.json",
        &zipzi_editor_core::ShortcutOverrides::default(),
    )?;
    reload(cx);
    Ok(())
}

pub(super) fn reload(cx: &mut App) {
    let store = cx.global::<settings::Settings>().store.clone();
    let settings = settings::Settings::from_store(store, cx.keyboard_mapper().as_ref());
    cx.set_global(settings);
    let base = cx.global::<KitBindings>().0.clone();
    cx.clear_key_bindings();
    cx.bind_keys(base);
    install(cx);
}

fn display_binding(key: &str) -> String {
    let keystroke = gpui_kit::Keystroke::parse_with_os(key, crate::settings::keyboard_os())
        .expect("validated binding");
    let mut label = Kbd::format(&keystroke);
    // GPUI Kit currently paints both keys as ⌫ on macOS.
    if cfg!(target_os = "macos") && keystroke.key == "delete" && label.ends_with('⌫') {
        label.pop();
        label.push('⌦');
    }
    label
}

pub(super) fn show(window: &mut Window, cx: &mut App) {
    let settings = cx.global::<settings::Settings>();
    let list = COMMANDS
        .iter()
        // Keep existing shortcut files with layout.reset readable.
        .filter(|spec| spec.id != zipzi_editor_core::CommandId::ResetLayout)
        .map(|spec| {
            format!(
                "{}  {}",
                t!(spec.label),
                settings
                    .bindings
                    .iter()
                    .filter(|b| b.command == spec.id)
                    .map(|b| display_binding(&b.key))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let text = format!(
        "{}\n\n{}",
        settings.store.root().join("keybindings.json").display(),
        list
    );
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(t!("menu.shortcuts")).child(text.clone())
    });
}

#[cfg(test)]
mod tests {
    use super::{RunCommand, display_binding, scope};
    use gpui_kit::component::input;
    use gpui_kit::{DummyKeyboardMapper, KeyBinding, KeyContext, Keymap, Keystroke};
    use zipzi_editor_core::{CommandId, ShortcutOverride, ShortcutOverrides};
    #[test]
    fn shortcut_list_distinguishes_backward_and_forward_delete() {
        assert_ne!(display_binding("backspace"), display_binding("delete"));
        if cfg!(target_os = "macos") {
            assert_eq!(display_binding("backspace"), "⌫");
            assert_eq!(display_binding("delete"), "⌦");
        } else {
            assert_eq!(display_binding("backspace"), "Backspace");
            assert_eq!(display_binding("delete"), "Delete");
        }
    }
    #[gpui_kit::test]
    fn effective_keymap_has_no_old_binding_and_contexts_protect_text(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let overrides = ShortcutOverrides {
            bindings: vec![ShortcutOverride {
                platform: None,
                command: CommandId::Open,
                keys: vec!["cmd-alt-o".into()],
            }],
        };
        let effective = overrides
            .resolve(&crate::settings::keyboard_policy(), |s| {
                crate::settings::normalize_key(s, &DummyKeyboardMapper)
            })
            .unwrap();
        let mut bindings: Vec<KeyBinding> = effective
            .iter()
            .map(|b| {
                cx.update(|cx| {
                    KeyBinding::load(
                        &b.key,
                        Box::new(RunCommand::new(b.command)),
                        Some(
                            gpui_kit::KeyBindingContextPredicate::parse(scope(
                                b.command.spec().scope,
                            ))
                            .unwrap()
                            .into(),
                        ),
                        false,
                        None,
                        cx,
                    )
                    .unwrap()
                })
            })
            .collect();
        bindings.insert(
            0,
            KeyBinding::new(
                "enter",
                input::Enter {
                    secondary: false,
                    shift: false,
                },
                Some("Input"),
            ),
        );
        let keymap = Keymap::new(bindings);
        let find = |key: &str, context: &str| {
            keymap
                .bindings_for_input(
                    &[Keystroke::parse_with_os(key, crate::settings::keyboard_os()).unwrap()],
                    &context
                        .split(" > ")
                        .map(|c| KeyContext::parse(c).unwrap())
                        .collect::<Vec<_>>(),
                )
                .0
                .len()
        };
        assert_eq!(find("cmd-o", "ZipziEditor"), 0);
        assert_eq!(find("cmd-alt-o", "ZipziEditor > Input"), 0);
        assert_eq!(find("v", "ZipziEditor > Input"), 0);
        assert_eq!(find("cmd-z", "ZipziEditor > Input"), 0);
        assert_eq!(find("space", "ZipziEditor > Input"), 0);
        assert_eq!(find("space", "ZipziEditor"), 0);
        assert_eq!(find("space", "ZipziEditor > ZipziViewport"), 0);
        assert_eq!(find("space", "ZipziEditor ZipziModal"), 0);
        assert_eq!(find("v", "ZipziEditor > ZipziViewport"), 0);
        assert_eq!(find("cmd-c", "ZipziEditor > ZipziTimeline"), 0);
        assert_eq!(find("cmd-c", "ZipziEditor > ZipziViewport"), 0);
        assert_eq!(find("cmd-c", "ZipziEditor > ZipziTimeline > Input"), 0);
        assert_eq!(find("left", "ZipziEditor > ZipziTimeline"), 0);
        assert_eq!(find("left", "ZipziEditor > ZipziViewport"), 0);
        assert_eq!(find("left", "ZipziEditor ZipziModal > ZipziTimeline"), 0);
        assert_eq!(find("cmd-s", "ZipziEditor ZipziModal"), 0);
        assert_eq!(find("alt-up", "ZipziEditor > ZipziPalette"), 1);
        assert_eq!(find("alt-down", "ZipziEditor > ZipziPalette"), 1);
        assert_eq!(find("alt-up", "ZipziEditor > ZipziPalette > Input"), 0);
        assert_eq!(find("alt-up", "ZipziEditor > ZipziTimeline"), 0);
        assert_eq!(find("alt-up", "ZipziEditor ZipziModal > ZipziPalette"), 0);
        assert_eq!(find("escape", "ZipziEditor > Input"), 1);
        assert_eq!(find("enter", "ZipziEditor > Input"), 2);
        let contexts = [
            KeyContext::parse("ZipziEditor").unwrap(),
            KeyContext::parse("Input").unwrap(),
        ];
        let matched = keymap
            .bindings_for_input(&[Keystroke::parse("enter").unwrap()], &contexts)
            .0;
        assert!(
            matched[0]
                .action()
                .as_any()
                .downcast_ref::<RunCommand>()
                .is_some_and(|a| a.id == CommandId::CommitProperty)
        );
        assert_eq!(find("enter", "ZipziEditor ZipziModal > Input"), 1);
        assert_eq!(find("enter", "ZipziEditor > List > Input"), 1);
        assert_eq!(find("escape", "ZipziEditor > List > Input"), 0);
        assert_eq!(find("v", "ZipziEditor > ZipziViewport > Input"), 0);
        assert_eq!(find("escape", "ZipziEditor > ZipziViewport"), 0);
        assert_eq!(
            keymap
                .bindings_for_action(&RunCommand::new(CommandId::Open))
                .count(),
            1
        );
        assert_eq!(
            keymap
                .bindings_for_action(&RunCommand::new(CommandId::Save))
                .count(),
            1
        );
        let editor = zipzi_editor_core::Editor::new().unwrap();
        let saved_menu_action = RunCommand::targeted(
            editor
                .command(CommandId::Save)
                .with_source(zipzi_editor_core::CommandSource::NativeMenu),
        );
        assert_eq!(keymap.bindings_for_action(&saved_menu_action).count(), 1);
    }
}
