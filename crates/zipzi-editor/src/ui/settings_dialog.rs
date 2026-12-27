use super::color_picker::{ColorField, ColorPickerEvent, ColorPickerState};
use super::compact;
use crate::theme::{self, ObjectColorKind};
use crate::{EditorView, settings::Settings, t};
use gpui_kit::component::{
    ActiveTheme, WindowExt,
    button::Button,
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
    radio::{Radio, RadioGroup},
};
use gpui_kit::{prelude::*, *};
use zipzi_editor_core::UnmarkedAtlasAlpha;

const ATLAS_ALPHA_OPTIONS: [(UnmarkedAtlasAlpha, &str); 3] = [
    (
        UnmarkedAtlasAlpha::SpineDefault,
        "settings.spine_alpha_default",
    ),
    (
        UnmarkedAtlasAlpha::Straight,
        "settings.spine_alpha_straight",
    ),
    (
        UnmarkedAtlasAlpha::Premultiplied,
        "settings.spine_alpha_premultiplied",
    ),
];

struct Preferences {
    owner: WeakEntity<EditorView>,
    version: Entity<InputState>,
    _version_subscription: Subscription,
    error: Option<String>,
    colors: Vec<(ObjectColorKind, Entity<ColorPickerState>, Subscription)>,
}

impl EditorView {
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let owner = cx.entity().downgrade();
        let preferences = cx.new(|cx| {
            let colors = ObjectColorKind::ALL
                .into_iter()
                .map(|kind| {
                    let picker =
                        cx.new(|cx| ColorPickerState::new(kind.swatch(cx), false, window, cx));
                    let owner = owner.clone();
                    let subscription = cx.subscribe_in(
                        &picker,
                        window,
                        move |this: &mut Preferences, _, event, _, cx| {
                            let color = match event {
                                ColorPickerEvent::Commit(value) => Some(theme::to_rgb8(*value)),
                                ColorPickerEvent::Reset => None,
                                _ => return,
                            };
                            let result = cx.global_mut::<Settings>().set_object_color(kind, color);
                            this.error = result.err().map(|error| error.to_string());
                            if this.error.is_none() {
                                _ = owner.update(cx, |owner, cx| {
                                    let parameter_group = kind == ObjectColorKind::ParameterGroup;
                                    if !parameter_group {
                                        owner.notify_canvas(cx);
                                    }
                                    if let Some(dock) = &owner.dock {
                                        use zipzi_editor_core::PanelKind::*;
                                        let panels = if parameter_group {
                                            &[Parameters, Properties][..]
                                        } else {
                                            &[BoneTree, Deformers, PartsTree, Properties]
                                        };
                                        dock.notify_displayed(panels, cx);
                                    }
                                });
                            }
                            cx.notify();
                        },
                    );
                    (kind, picker, subscription)
                })
                .collect();
            let initial = cx
                .global::<Settings>()
                .spine_version_label
                .clone()
                .unwrap_or_default();
            let placeholder = self.editor.document().map_or_else(
                || t!("settings.spine_version_auto").into_owned(),
                |doc| {
                    zipzi_project::spine::export::automatic_version(&doc.skeletal_document())
                        .to_owned()
                },
            );
            let version = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(initial)
            });
            let subscription = cx.subscribe(
                &version,
                |this: &mut Preferences, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let label = input.read(cx).value().trim().to_owned();
                        let settings = cx.global_mut::<Settings>();
                        this.error = match settings.store.write("spine-version-label.json", &label)
                        {
                            Ok(()) => {
                                settings.spine_version_label = (!label.is_empty()).then_some(label);
                                None
                            }
                            Err(e) => Some(e.to_string()),
                        };
                        cx.notify();
                    }
                },
            );
            Preferences {
                owner,
                version,
                _version_subscription: subscription,
                error: None,
                colors,
            }
        });
        window.open_dialog(cx, move |dialog, window, cx| {
            dialog
                .title(t!("settings.title"))
                .w(compact::scaled(480., cx).min(window.viewport_size().width - px(24.)))
                .child(preferences.clone())
        });
    }
}

impl Render for Preferences {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors: Vec<_> = self
            .colors
            .iter()
            .map(|(kind, picker, _)| {
                let label = t!(kind.label()).into_owned();
                let color = kind.swatch(cx);
                picker.update(cx, |picker, cx| {
                    picker.sync(color, label.clone(), false, window, cx)
                });
                compact::inline_property_row(
                    label,
                    ColorField::new(format!("settings-color-{kind:?}"), picker).reset_override(),
                    cx,
                )
            })
            .collect();
        div()
            .id("editor-settings")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(compact::rem(compact::BODY))
            .child(compact::inline_property_row(
                t!("menu.shortcuts").into_owned(),
                compact::button(Button::new("settings-shortcuts"))
                    .label(format!(
                        "{}…",
                        cx.global::<Settings>().shortcut_preset.name()
                    ))
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.close_dialog(cx);
                        crate::keybindings::show(this.owner.clone(), window, cx);
                    })),
                cx,
            ))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("settings.object_colors")),
            )
            .child(div().flex().flex_col().gap_1().children(colors))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(compact::rem(compact::PANEL_GAP))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t!("settings.export_spine")),
                    )
                    .child(
                        Checkbox::new("settings-bake-spine")
                            .label(t!("settings.bake_spine").into_owned())
                            .checked(cx.global::<Settings>().bake_spine)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                let settings = cx.global_mut::<Settings>();
                                this.error = match settings.store.write("spine-bake.json", checked)
                                {
                                    Ok(()) => {
                                        settings.bake_spine = *checked;
                                        None
                                    }
                                    Err(e) => Some(e.to_string()),
                                };
                                cx.notify();
                            })),
                    )
                    .child(compact::inline_property_row(
                        t!("settings.spine_version_label").into_owned(),
                        compact::input(
                            Input::new(&self.version).id("settings-spine-version-label"),
                        ),
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(compact::rem(compact::CAPTION))
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("settings.spine_version_hint")),
                    ),
            )
            .child(
                div()
                    .id("settings-import")
                    .test_support()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("settings.import")),
            )
            .child(
                Checkbox::new("settings-merge-spine")
                    .label(t!("settings.merge_spine_slots").into_owned())
                    .checked(cx.global::<Settings>().import.spine_merge_single_mesh_slots)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        let settings = cx.global_mut::<Settings>();
                        let mut import = settings.import;
                        import.spine_merge_single_mesh_slots = *checked;
                        this.error = settings.set_import(import).err().map(|e| e.to_string());
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("settings.merge_spine_hint")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(t!("settings.spine_alpha"))
                    .child(
                        RadioGroup::horizontal("settings-spine-alpha")
                            .selected_index(ATLAS_ALPHA_OPTIONS.iter().position(|(mode, _)| {
                                *mode == cx.global::<Settings>().import.spine_unmarked_atlas_alpha
                            }))
                            .children(ATLAS_ALPHA_OPTIONS.map(|(_, label)| {
                                Radio::from(SharedString::from(t!(label).into_owned()))
                            }))
                            .on_change(cx.listener(|this, selected: &usize, _, cx| {
                                let settings = cx.global_mut::<Settings>();
                                let mut import = settings.import;
                                import.spine_unmarked_atlas_alpha =
                                    ATLAS_ALPHA_OPTIONS[*selected].0;
                                this.error =
                                    settings.set_import(import).err().map(|e| e.to_string());
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("settings.spine_alpha_hint")),
                    ),
            )
            .children(
                self.error
                    .as_ref()
                    .map(|error| div().text_color(cx.theme().danger).child(error.clone())),
            )
    }
}
