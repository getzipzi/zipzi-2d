//! Preview effective shortcuts without mutating the running keymap or the user's overrides.
use super::*;
use crate::{settings::Settings, ui::compact};
use gpui_kit::component::{
    ActiveTheme, Disableable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use zipzi_editor_core::{
    COMMANDS, CommandId, LocalShortcut, ShortcutCollision, ShortcutConflict, ShortcutPreset,
};

impl EditorView {
    pub(crate) fn shortcuts_changed(&mut self, cx: &mut Context<Self>) {
        self.editor.shortcut_preset = cx.global::<Settings>().shortcut_preset;
        self.menus.state = Default::default();
        self.menus.invalidate();
        workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
        self.redraw(cx);
    }
}

fn scope_label(command: CommandId) -> String {
    use CommandScope::*;
    t!(match command.spec().scope {
        Window => "shortcuts.window",
        Document => "shortcuts.document",
        Viewport if command.bone_transform().is_some() => "shortcuts.bones",
        Viewport => "shortcuts.viewport",
        Timeline if command == CommandId::TimelineKeySelection => "timeline.editor",
        Timeline => "shortcuts.timeline",
        Property => "shortcuts.property",
        Palette => "shortcuts.palette",
        Objects if matches!(command, CommandId::StartIk | CommandId::SetBoneParent) =>
            "shortcuts.bones",
        Objects => "shortcuts.objects",
    })
    .into_owned()
}

fn command_label(id: CommandId) -> String {
    format!("{} ({})", t!(id.spec().label), scope_label(id))
}

pub(crate) fn conflict_label(conflict: &ShortcutConflict) -> String {
    t!(
        "shortcuts.conflict",
        key = display_binding(&conflict.key),
        kept = command_label(conflict.kept),
        skipped = command_label(conflict.skipped)
    )
    .into_owned()
}

fn local_area(local: LocalShortcut) -> String {
    use LocalShortcut::*;
    let area = t!(match local {
        TreeNavigation | TreeExtend => "shortcuts.palette",
        InputStep | InputConfirm => "shortcuts.input",
        ContextMenu | Cancel => "shortcuts.window",
        _ => "shortcuts.viewport",
    });
    t!("shortcuts.fixed", area = area).into_owned()
}

fn local_label(local: LocalShortcut, preset: ShortcutPreset) -> String {
    use LocalShortcut::*;
    if matches!(local, NudgeShift | NudgeAlt | NudgeBoth) {
        let shift = local != NudgeAlt;
        let alt = local != NudgeShift;
        return t!(
            "shortcuts.nudge_step",
            bone = preset.nudge_step(shift, alt),
            object = ShortcutPreset::Zipzi.nudge_step(shift, alt)
        )
        .into_owned();
    }
    t!(match local {
        Nudge | NudgeShift | NudgeAlt | NudgeBoth => "shortcuts.nudge",
        ConfirmBones => "shortcuts.confirm_bones",
        FinishPath => "shortcuts.finish_path",
        Cancel => "shortcuts.cancel_local",
        TreeNavigation => "shortcuts.navigate_tree",
        TreeExtend => "shortcuts.extend_tree",
        InputStep => "shortcuts.input_step",
        InputConfirm => "shortcuts.input_confirm",
        ContextMenu => "shortcuts.context_menu",
    })
    .into_owned()
}

pub(crate) fn error_label(error: &anyhow::Error, preset: ShortcutPreset) -> String {
    let (key, first, second) = match error.downcast_ref::<ShortcutCollision>() {
        Some(ShortcutCollision::Commands { key, first, second }) => {
            (key, command_label(*first), command_label(*second))
        }
        Some(ShortcutCollision::Local {
            key,
            command,
            local,
        }) => (
            key,
            command_label(*command),
            format!("{} ({})", local_label(*local, preset), local_area(*local)),
        ),
        None => return error.to_string(),
    };
    t!(
        "shortcuts.collision",
        key = display_binding(key),
        first = first,
        second = second
    )
    .into_owned()
}

fn keys_or_unbound(keys: &[&str]) -> String {
    if keys.is_empty() {
        t!("shortcuts.unbound").into_owned()
    } else {
        display_keys(keys)
    }
}

struct Picker {
    owner: WeakEntity<EditorView>,
    original: ShortcutOverrides,
    selected: ShortcutPreset,
    bindings: Vec<EffectiveBinding>,
    conflicts: Vec<ShortcutConflict>,
    error: Option<String>,
    search: Entity<InputState>,
    scroll: ScrollHandle,
    _subscription: Subscription,
}

pub(crate) fn show(owner: WeakEntity<EditorView>, window: &mut Window, cx: &mut App) {
    let picker = cx.new(|cx| {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("shortcuts.search")));
        let subscription = cx.subscribe(&search, |this: &mut Picker, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.scroll.set_offset(Default::default());
                cx.notify();
            }
        });
        let settings = cx.global::<Settings>();
        let source = settings.store.read::<ShortcutOverrides>("keybindings.json");
        let mut picker = Picker {
            owner,
            original: ShortcutOverrides::default(),
            selected: settings.shortcut_preset,
            bindings: settings.bindings.clone(),
            conflicts: vec![],
            error: None,
            search,
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        };
        match source {
            Err(error) => picker.error = Some(error.to_string()),
            Ok(config) => {
                picker.original = config.unwrap_or_default();
                picker.preview(picker.original.preset, cx);
            }
        }
        picker
    });
    window.open_dialog(cx, move |dialog, window, cx| {
        dialog
            .title(t!("menu.shortcuts"))
            .w(compact::scaled(640., cx).min(window.viewport_size().width - px(24.)))
            .child(picker.clone())
    });
}

impl Picker {
    fn preview(&mut self, preset: ShortcutPreset, cx: &App) {
        let mut config = self.original.clone();
        config.preset = preset;
        let mut conflicts = Vec::new();
        match config.resolve_with_notices(
            &settings::keyboard_policy(),
            |key| settings::normalize_key(key, cx.keyboard_mapper().as_ref()),
            &mut conflicts,
        ) {
            Ok(bindings) => {
                self.selected = preset;
                self.bindings = bindings;
                self.conflicts = conflicts;
                self.scroll.set_offset(Default::default());
            }
            Err(error) => self.error = Some(error_label(&error, preset)),
        }
    }

    fn apply(&self, cx: &mut App) -> anyhow::Result<()> {
        let mut config = cx
            .global::<Settings>()
            .store
            .read::<ShortcutOverrides>("keybindings.json")?
            .unwrap_or_default();
        anyhow::ensure!(config == self.original, "{}", t!("shortcuts.stale"));
        config.preset = self.selected;
        super::save(&config, cx)?;
        self.owner
            .update(cx, |view, cx| view.shortcuts_changed(cx))?;
        Ok(())
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<Settings>();
        let active = settings.shortcut_preset;
        let muted = cx.theme().muted_foreground;
        let query = self.search.read(cx).value().trim().to_lowercase();
        // Also match "shift+k" or "cmd-k" when the display uses platform symbols.
        let query_key =
            settings::keyboard_policy().expand(&query.replace('+', "-").replace(' ', ""));
        let mut rows = Vec::new();
        let mut add_row =
            |id: String, label: String, scope: String, before: &[&str], after: &[&str]| {
                let assigned = !after.is_empty();
                let changed = before != after;
                let text = if changed {
                    format!("{} → {}", keys_or_unbound(before), keys_or_unbound(after))
                } else {
                    keys_or_unbound(after)
                };
                let summary = format!("{label}  {scope}  {text}");
                if !query.is_empty()
                    && !summary.to_lowercase().contains(&query)
                    && !before
                        .iter()
                        .chain(after)
                        .any(|key| key.contains(&query_key))
                {
                    return;
                }
                // A single letter such as K also occurs in many command names.
                let exact = before.iter().chain(after).any(|key| *key == query_key);
                rows.push((
                    (!exact, !changed, !assigned),
                    div()
                        .id(SharedString::from(format!("shortcut-{id}")))
                        .test_support()
                        .aria_label(summary)
                        .flex()
                        .items_center()
                        .gap_2()
                        .py_1()
                        .px_2()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(div().flex_1().min_w_0().child(label))
                        .child(div().w(compact::rem(110.)).text_color(muted).child(scope))
                        .child(
                            div()
                                .w(compact::rem(185.))
                                .flex()
                                .justify_end()
                                .when(changed, |el| {
                                    el.text_color(cx.theme().primary)
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .child(text),
                        ),
                ));
            };
        for spec in COMMANDS {
            add_row(
                format!("{:?}", spec.id),
                t!(spec.label).into_owned(),
                scope_label(spec.id),
                &command_keys(&settings.bindings, spec.id),
                &command_keys(&self.bindings, spec.id),
            );
        }
        for &local in LocalShortcut::ALL {
            add_row(
                format!("local-{local:?}"),
                local_label(local, self.selected),
                local_area(local),
                local.keys(),
                local.keys(),
            );
        }
        for hold in [
            HoldShortcut::Brush,
            HoldShortcut::Weights,
            HoldShortcut::Glue,
            HoldShortcut::DrawOrder,
        ] {
            let area = if matches!(hold, HoldShortcut::DrawOrder) {
                t!("shortcuts.objects")
            } else {
                t!("shortcuts.viewport")
            };
            add_row(
                format!("hold-{hold:?}"),
                hold.label(),
                t!("shortcuts.held", area = area).into_owned(),
                &hold.keys(&settings.bindings),
                &hold.keys(&self.bindings),
            );
        }
        rows.sort_by_key(|(priority, _)| *priority);
        let list = div()
            .id("shortcut-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(
                self.conflicts
                    .iter()
                    .map(|conflict| div().py_1().child(conflict_label(conflict))),
            )
            .when(rows.is_empty(), |el| el.child(t!("shortcuts.empty")))
            .children(rows.into_iter().map(|(_, row)| row));
        let selected = self.selected;
        let fine = if selected == ShortcutPreset::Spine {
            "Shift"
        } else if cfg!(target_os = "macos") {
            "⌥"
        } else {
            "Alt"
        };
        div()
            .id("shortcut-picker")
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .h(compact::scaled(452., cx)
                .min((window.viewport_size().height - px(175.)).max(px(220.))))
            .text_size(compact::rem(compact::BODY))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .items_center()
                    .children(ShortcutPreset::ALL.map(|preset| {
                        compact::toggle(Button::new(preset.name()), preset == selected)
                            .label(preset.name())
                            .disabled(self.error.is_some())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.preview(preset, cx);
                                cx.notify();
                            }))
                    }))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_color(muted)
                            .child(t!("shortcuts.current", preset = active.name())),
                    ),
            )
            .child(t!(
                "shortcuts.gestures",
                fine = fine,
                snap = selected.rotation_snap()
            ))
            .when(!self.conflicts.is_empty(), |el| {
                el.child(
                    div()
                        .id("shortcut-conflicts")
                        .test_support()
                        .child(t!("shortcuts.kept", count = self.conflicts.len())),
                )
            })
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    div()
                        .id("shortcut-error")
                        .test_support()
                        .text_color(cx.theme().danger)
                        .child(error),
                )
            })
            .child(compact::input(
                Input::new(&self.search).id("shortcut-search"),
            ))
            .child(compact::scroll_frame(list, &self.scroll))
            .child(
                div()
                    .text_color(muted)
                    .text_size(compact::rem(compact::CAPTION))
                    .child(
                        settings
                            .store
                            .root()
                            .join("keybindings.json")
                            .display()
                            .to_string(),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        compact::button(Button::new("shortcut-cancel"))
                            .label(t!("shortcuts.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        compact::button(Button::new("shortcut-apply"))
                            .primary()
                            .label(t!("shortcuts.apply"))
                            .disabled(self.error.is_some() || selected == active)
                            .on_click(cx.listener(|this, _, window, cx| match this.apply(cx) {
                                Ok(()) => window.close_dialog(cx),
                                Err(error) => {
                                    this.error = Some(error_label(&error, this.selected));
                                    cx.notify();
                                }
                            })),
                    ),
            )
    }
}
