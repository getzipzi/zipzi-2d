//! Resource browsing shares the toolbar and compact rows used by Modeling panels.
use super::*;
use crate::authoring::{
    AuthoringContext,
    animation::{self as authoring, AnimationAction},
};
use crate::panels::toolbar::PanelToolbar;
use crate::panels::{
    group_header,
    sorting::{self, SortItem},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon,
    button::ButtonRounded,
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
};
use std::collections::{HashMap, HashSet};
use zipzi_editor_core::{CommandId, DocumentId, MotionSelection};
use zipzi_editor_core::{ObjectKind, ObjectRef};

mod expressions;
mod motions;

type RenderRow =
    Box<dyn Fn(&AnimationPanel, &mut Window, &mut Context<AnimationPanel>) -> AnyElement>;

struct ResourceRows {
    rows: Vec<RenderRow>,
    choices: Vec<(usize, Choice)>,
    selected_cursor: Option<usize>,
}

#[derive(Default)]
pub(super) struct ViewState {
    collapsed: HashSet<Option<String>>,
    cursor: Option<usize>,
    focused: Option<ObjectRef>,
    anchor: Option<ObjectRef>,
    pub(super) scroll: UniformListScrollHandle,
    objects: Vec<ObjectRef>,
}

#[derive(Default)]
pub(super) struct ResourceList {
    document: Option<DocumentId>,
    pub(super) view: ViewState,
    documents: HashMap<DocumentId, ViewState>,
}

#[derive(Clone)]
enum Choice {
    Inspect(ObjectRef),
    Motion(MotionSelection),
    Expression(String),
}

impl Choice {
    fn object(&self) -> ObjectRef {
        match self {
            Self::Inspect(object) => object.clone(),
            Self::Motion(motion) => ObjectRef::new(
                ObjectKind::MotionRegistration,
                motion.entry.as_ref().unwrap(),
            ),
            Self::Expression(id) => ObjectRef::new(ObjectKind::Expression, id),
        }
    }
}

// Extending a selection uses visible list order. It never starts playback or a preview.
pub(super) fn select_rows(
    editor: &mut zipzi_editor_core::Editor,
    document: DocumentId,
    row: &ObjectRef,
    modifiers: Modifiers,
    visible: &[ObjectRef],
    anchor: Option<&ObjectRef>,
) -> anyhow::Result<()> {
    if !row.kind.is_library_object()
        || !(modifiers.shift || crate::settings::primary_modifier(modifiers))
    {
        if editor
            .workspace_selection()
            .iter()
            .any(|o| o.kind.is_library_object())
        {
            editor.select_workspace_objects(document, vec![])?;
        }
        return editor.inspect_authoring_object(document, row.clone());
    }
    let section = row.kind.asset_kind().unwrap();
    let target = zipzi_editor_core::CommandTarget::AnimationLibrary { document, section };
    let objects = crate::authoring::object_clipboard::extend_selection(
        editor.object_clipboard_selection(target).into_owned(),
        row,
        modifiers,
        visible,
        anchor,
    );
    editor.select_workspace_objects(document, objects)
}

impl AnimationPanel {
    fn choose(
        &mut self,
        document: DocumentId,
        choice: Choice,
        modifiers: Modifiers,
        play: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let focus = self.focus.clone();
        let focused = choice.object();
        let _ = self.owner.update(cx, |owner, cx| {
            if owner.modal || owner.editor.is_busy() || owner.editor.active_id() != Some(document) {
                return;
            }
            if !owner.prepare_property_inputs(document, window, cx) {
                return;
            }
            window.focus(&focus, cx);
            if modifiers.shift || crate::settings::primary_modifier(modifiers) {
                let view = &self.content.resources().view;
                let result = select_rows(
                    &mut owner.editor,
                    document,
                    &focused,
                    modifiers,
                    &view.objects,
                    view.anchor.as_ref(),
                );
                owner.complete_edit(result, cx);
                return;
            }
            if owner
                .editor
                .workspace_selection()
                .iter()
                .any(|o| o.kind.is_library_object())
            {
                let result = owner.editor.select_workspace_objects(document, vec![]);
                if result.is_err() {
                    owner.complete_edit(result, cx);
                    return;
                }
            }
            let mut timeline = true;
            let keep_clock = !play
                && matches!(&choice, Choice::Motion(m)
                if owner.editor.animation().is_some_and(|a| a.motion.as_ref() == Some(m)));
            let result = match choice {
                Choice::Inspect(object) => {
                    timeline = false;
                    owner.editor.inspect_authoring_object(document, object)
                }
                Choice::Motion(selection) => {
                    let source = ObjectRef::new(ObjectKind::Motion, &selection.clip_id);
                    let key = zipzi_editor_core::AssetKey::Motion(selection);
                    let playable = owner.editor.document().is_some_and(|doc| {
                        doc.asset_index().find(&key).is_some_and(|r| r.playable)
                    });
                    if !playable {
                        timeline = false;
                        owner.show_object_properties(document, source, window, cx)
                    } else if play {
                        owner.editor.open_asset(document, &key)
                    } else {
                        owner.editor.inspect_asset(document, &key)
                    }
                }
                Choice::Expression(id) => owner.editor.open_expression(document, &id),
            };
            if result.is_ok() && timeline {
                owner.show_panel(PanelKind::FunctionEditor, window, cx);
            }
            let start = play && timeline && result.is_ok();
            if !keep_clock && timeline {
                owner.presentation.animation_anchor = None;
            }
            owner.complete_edit(result, cx);
            if start {
                owner.run_command(CommandId::PlayPause, window, cx);
            }
        });
        if !modifiers.shift {
            self.content.resources_mut().view.anchor = Some(focused.clone());
        }
        self.content.resources_mut().view.focused = Some(focused);
        cx.notify();
    }

    pub(super) fn render_header_toolbar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.kind == PanelKind::AnimationPose {
            return self.pose_toolbar(window, cx);
        }
        if self.content.browse.section == Some(AssetKind::Physics) {
            return self.physics_list_toolbar(window, cx);
        }
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let dialog = window.has_active_dialog(cx);
        let state = owner.read(cx);
        let Some(id) = state.editor.active_id() else {
            return Empty.into_any_element();
        };
        let disabled = state.modal || state.editor.is_busy() || dialog;
        let motion_panel = self.content.browse.section == Some(AssetKind::Motions);
        let prefix = if motion_panel {
            "animation-motion"
        } else {
            "animation-expression"
        };
        let mut toolbar = PanelToolbar::new(SharedString::from(format!("{prefix}-toolbar")));
        let context = AuthoringContext::capture(&state.editor);
        let selection = authoring::selection(&state.editor, motion_panel);
        if motion_panel {
            let owner = self.owner.clone();
            toolbar = toolbar.control(
                super::super::toolbar::new_object_button("animation-motion-create", disabled)
                    .dropdown_menu(move |menu, window, cx| {
                        motion_creation_menu(menu, owner.clone(), id, window, cx)
                    }),
            );
        }
        if !motion_panel
            && let Some(availability) =
                AnimationAction::Create(ObjectKind::Expression, selection.clone())
                    .availability(&state.editor)
        {
            let kind = ObjectKind::Expression;
            let unavailable = disabled || !availability.enabled;
            let hint = availability
                .reason
                .unwrap_or_else(|| authoring::create_label(kind));
            let owner = self.owner.clone();
            let selection = selection.clone();
            toolbar = toolbar.action(move |_| {
                Button::new("animation-new-expression")
                    .icon(IconName::Plus)
                    .accessibility_label(authoring::create_label(kind))
                    .tooltip(hint.clone())
                    .disabled(unavailable)
                    .on_click(move |_, window, cx| {
                        if let Some(context) = context {
                            let _ = owner.update(cx, |owner, cx| {
                                owner.run_animation_action(
                                    context,
                                    AnimationAction::Create(kind, selection.clone()),
                                    window,
                                    cx,
                                )
                            });
                        }
                    })
            });
        }
        if motion_panel {
            let owner = self.owner.clone();
            let at = selection.clone();
            let availability =
                AnimationAction::AddMotionReference(at.clone()).availability(&state.editor);
            let unavailable = disabled || availability.as_ref().is_none_or(|a| !a.enabled);
            let hint = availability
                .and_then(|a| a.reason)
                .unwrap_or_else(|| t!("authoring.add_motion_reference").into());
            toolbar = toolbar.control(
                crate::ui::compact::header_button(Button::new("animation-add-motion-reference"))
                    .icon(IconName::Link)
                    .ghost()
                    .accessibility_label(t!("authoring.add_motion_reference"))
                    .tooltip(hint.clone())
                    .disabled(unavailable)
                    .on_click(move |_, window, cx| {
                        if let Some(context) = context {
                            let _ = owner.update(cx, |v, cx| {
                                v.run_animation_action(
                                    context,
                                    AnimationAction::AddMotionReference(at.clone()),
                                    window,
                                    cx,
                                )
                            });
                        }
                    }),
            );
        }
        if !motion_panel {
            let owner = self.owner.clone();
            let unavailable = disabled
                || !state
                    .editor
                    .command_available(state.editor.command(CommandId::ClearExpression));
            toolbar = toolbar.action(move |_| {
                Button::new("animation-clear-expression")
                    .icon(IconName::Eraser)
                    .ghost()
                    .accessibility_label(t!("workspace.clear_expression"))
                    .tooltip(t!("workspace.clear_hint"))
                    .disabled(unavailable)
                    .on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            if owner.editor.active_id() == Some(id) {
                                owner.run_command(CommandId::ClearExpression, window, cx);
                            }
                        });
                    })
            });
        }
        toolbar.into_any_element()
    }

    pub(super) fn render_resources(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let document = owner.read(cx).editor.active_id();
        let resources = self.content.resources_mut();
        if resources.document != document {
            let old = std::mem::take(&mut resources.view);
            if let Some(id) = resources.document {
                resources.documents.insert(id, old);
            }
            resources.view = document
                .and_then(|id| resources.documents.remove(&id))
                .unwrap_or_default();
            resources.document = document;
        }
        let dialog = window.has_active_dialog(cx);
        let state = owner.read(cx);
        let open_documents = state.editor.documents();
        self.content
            .resources_mut()
            .documents
            .retain(|id, _| open_documents.iter().any(|doc| doc.id == *id));
        let Some(id) = document else {
            return div()
                .p_3()
                .text_xs()
                .child(t!("editor.welcome"))
                .into_any_element();
        };
        // The tab remains open while its session is owned by the save worker.
        let Some(document) = state.editor.document() else {
            return div().into_any_element();
        };
        let location = self
            .location
            .take()
            .filter(|(doc, _)| *doc == id)
            .map(|(_, mut object)| {
                let index = document.object_index();
                let mut seen = HashSet::new();
                while !matches!(
                    object.kind,
                    zipzi_editor_core::ObjectKind::Motion
                        | zipzi_editor_core::ObjectKind::MotionGroup
                        | zipzi_editor_core::ObjectKind::MotionRegistration
                        | zipzi_editor_core::ObjectKind::Expression
                ) && seen.insert(object.clone())
                {
                    let Some(parent) = index
                        .incoming(&object)
                        .find(|r| r.kind == zipzi_editor_core::RelationKind::Contains)
                        .map(|r| r.source.clone())
                    else {
                        break;
                    };
                    object = parent;
                }
                object
            });
        let catalog = document.animation_catalog();
        let animation = state.editor.animation().unwrap();
        let location = location.map(|object| {
            if object.kind == ObjectKind::Motion {
                let selected = animation.motion.as_ref().filter(|m| m.clip_id == object.id);
                let resource = selected
                    .and_then(|selection| {
                        catalog.motions.iter().find(|r| &r.selection == selection)
                    })
                    .or_else(|| {
                        catalog
                            .motions
                            .iter()
                            .find(|r| r.selection.clip_id == object.id)
                    });
                if let Some(id) = resource.and_then(|r| r.selection.entry.as_ref()) {
                    return ObjectRef::new(ObjectKind::MotionRegistration, id);
                }
            }
            object
        });
        let expressions_visible = animation.preview_effects().expressions;
        let disabled = state.modal || state.editor.is_busy() || dialog;
        let motion_panel = self.content.browse.section == Some(AssetKind::Motions);
        let prefix = if motion_panel {
            "animation-motion"
        } else {
            "animation-expression"
        };
        let theme = cx.theme().clone();
        let ResourceRows {
            rows,
            choices,
            selected_cursor,
        } = if motion_panel {
            self.content
                .motions
                .list_rows(id, document, state, &catalog, location, disabled)
        } else {
            self.content
                .expressions
                .list_rows(id, state, &catalog, location, disabled)
        };
        let view = &mut self.content.resources_mut().view;
        view.objects = choices.iter().map(|(_, choice)| choice.object()).collect();
        if let Some(focused) = &view.focused {
            view.cursor = view.objects.iter().position(|object| object == focused);
        }
        let list_id = SharedString::from(format!("{prefix}-list"));
        let count = rows.len();
        let list = if count == 0 {
            let label = if motion_panel {
                t!("workspace.no_motions")
            } else {
                t!("workspace.no_expressions")
            };
            div()
                .id(list_id)
                .test_support()
                .p_2()
                .text_color(theme.muted_foreground)
                .child(label)
                .into_any_element()
        } else {
            let list = uniform_list(
                list_id,
                count,
                cx.processor(move |panel, range: std::ops::Range<usize>, window, cx| {
                    range
                        .map(|i| rows[i](panel, window, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.content.resources().view.scroll)
            .size_full();
            sorting::scroll_area(
                list,
                &self.sorting,
                &self.content.resources().view.scroll,
                count,
            )
            .test_support()
            .into_any_element()
        };
        div()
            .id(if motion_panel {
                "asset-motions"
            } else {
                "asset-expressions"
            })
            .map(|e| sorting::panel_actions(e, &self.sorting))
            .test_support()
            .track_focus(&self.focus)
            .key_context("ZipziDocument ZipziPalette")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .text_xs()
            .when(!motion_panel && !expressions_visible, |panel| {
                panel.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(t!("timeline.expression_hint")),
                )
            })
            .child(crate::ui::compact::scroll_frame(
                list,
                &self.content.resources().view.scroll,
            ))
            .when(motion_panel, |panel| {
                panel.child(sorting::root_drop_target(
                    "animation-motion-root-drop",
                    &self.sorting,
                    SortItem::ResourceRoot { motion: true },
                    cx,
                ))
            })
            .on_key_down(cx.listener(move |panel, event: &KeyDownEvent, window, cx| {
                if disabled || !panel.focus.is_focused(window) || choices.is_empty() {
                    return;
                }
                let current = panel
                    .content
                    .resources()
                    .view
                    .cursor
                    .or(selected_cursor)
                    .filter(|i| *i < choices.len());
                let next = match event.keystroke.key.as_str() {
                    "down" => Some(current.map_or(0, |i| (i + 1).min(choices.len() - 1))),
                    "up" => Some(current.map_or(choices.len() - 1, |i| i.saturating_sub(1))),
                    "left" | "right" => {
                        if let Some(i) = current {
                            if let Choice::Inspect(object) = &choices[i].1 {
                                let key = Some(object.id.clone());
                                if event.keystroke.key == "left" {
                                    panel.content.resources_mut().view.collapsed.insert(key);
                                } else {
                                    panel.content.resources_mut().view.collapsed.remove(&key);
                                }
                                cx.notify();
                                cx.stop_propagation();
                            }
                        }
                        return;
                    }
                    "enter" => {
                        if let Some(i) = current {
                            panel.choose(
                                id,
                                choices[i].1.clone(),
                                event.keystroke.modifiers,
                                false,
                                window,
                                cx,
                            );
                        }
                        cx.stop_propagation();
                        return;
                    }
                    _ => None,
                };
                if let Some(next) = next {
                    panel.content.resources_mut().view.cursor = Some(next);
                    panel.content.resources_mut().view.focused = Some(choices[next].1.object());
                    panel
                        .content
                        .resources()
                        .view
                        .scroll
                        .scroll_to_item(choices[next].0, ScrollStrategy::Top);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    pub(crate) fn movement_object(&self) -> Option<ObjectRef> {
        self.content
            .resources()
            .view
            .cursor
            .and_then(|i| self.content.resources().view.objects.get(i))
            .cloned()
    }

    pub(super) fn resource_row(
        &self,
        id: (&'static str, usize),
        selected: bool,
        cursor: usize,
        disabled: bool,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        group_header::item_style(
            div().id(id),
            selected,
            self.focus.is_focused(window) && self.content.resources().view.cursor == Some(cursor),
            disabled,
            cx,
        )
    }
}

fn motion_creation_menu(
    menu: PopupMenu,
    owner: WeakEntity<EditorView>,
    document: DocumentId,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let mut menu = crate::ui::compact::menu(menu);
    let Some(owner) = owner.upgrade() else {
        return menu;
    };
    if window.has_active_dialog(cx)
        || !owner.update(cx, |view, cx| {
            !view.modal
                && !view.editor.is_busy()
                && view.editor.active_id() == Some(document)
                && view.prepare_property_inputs(document, window, cx)
        })
    {
        return menu;
    }
    let state = owner.read(cx);
    let Some(context) = AuthoringContext::capture(&state.editor) else {
        return menu;
    };
    let selection = authoring::selection(&state.editor, true);
    for kind in [ObjectKind::Motion, ObjectKind::MotionGroup] {
        let action = AnimationAction::Create(kind, selection.clone());
        let Some(availability) = action.availability(&state.editor) else {
            continue;
        };
        let reason = availability.reason;
        let owner = owner.downgrade();
        menu = menu.item(PopupMenuItem::new(authoring::create_label(kind)).on_click(
            move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    if !view.authoring_menu_feedback(context, reason.as_deref(), window, cx) {
                        view.run_animation_action(context, action.clone(), window, cx);
                    }
                });
            },
        ));
    }
    menu
}
