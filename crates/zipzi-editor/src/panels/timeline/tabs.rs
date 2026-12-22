//! Tab navigation opens existing targets. Only the commands in the channel
//! toolbar create a call in the current function.
use super::*;
use gpui_kit::component::{Icon, tooltip::Tooltip};
use zipzi_editor_core::{AssetHost, AssetKey, EditTarget, EditingContextToken, PanelKind};

#[derive(Clone)]
enum Destination {
    ReturnToSource,
    CreateMotion,
    Follow(AssetHost, String),
    Browse,
    Parameters,
    Tab(String),
    Close(String),
    Sample(f32),
}

impl Destination {
    fn open(
        &self,
        owner: &WeakEntity<EditorView>,
        token: EditingContextToken,
        w: &mut Window,
        cx: &mut App,
    ) {
        let _ = owner.update(cx, |o, cx| {
            let doc = token.document;
            if o.modal
                || !o.editor.editing_context_token_valid(token)
                || !o.prepare_property_inputs(doc, w, cx)
            {
                return;
            }
            let previous_axis = o.editor.active_parameter_axis().map(str::to_owned);
            let result = match self {
                Self::ReturnToSource => o.editor.return_to_function_source(doc),
                Self::CreateMotion => o.editor.create_timeline_motion(doc).map(|_| ()),
                Self::Follow(host, call) => o.editor.follow_asset_at(doc, host, Some(call)),
                Self::Browse => {
                    return o.run_command(zipzi_editor_core::CommandId::SearchAssets, w, cx);
                }
                Self::Parameters => return o.show_panel(PanelKind::Parameters, w, cx),
                Self::Tab(id) => o.editor.activate_function_tab(doc, id),
                Self::Close(id) => o.editor.close_function_tab(doc, id),
                Self::Sample(value) => o.editor.seek_timeline(doc, *value),
            };
            if result.is_ok() {
                if let Some(axis) = o.editor.active_parameter_axis()
                    && (matches!(self, Self::Tab(_))
                        || matches!(self, Self::Close(_)) && previous_axis.as_deref() != Some(axis))
                {
                    let parameter = zipzi_editor_core::ObjectRef::new(
                        zipzi_editor_core::ObjectKind::Parameter,
                        axis,
                    );
                    o.reveal_visible_object(doc, &parameter, w, cx);
                }
                match self {
                    Self::Follow(AssetHost::Constraint(_), _) => {
                        o.show_panel(PanelKind::Constraints, w, cx)
                    }
                    Self::Follow(..) | Self::CreateMotion => {
                        o.show_panel(PanelKind::FunctionEditor, w, cx)
                    }
                    _ => {}
                }
            }
            o.complete_edit(result, cx);
        });
    }
}

fn kind(target: EditTarget) -> (IconName, String) {
    match target {
        EditTarget::Motion => (IconName::Film, t!("timeline.motions").into_owned()),
        EditTarget::Expression => (IconName::Shapes, t!("editor.expressions").into_owned()),
        EditTarget::Character => (
            IconName::SlidersHorizontal,
            t!("timeline.axes").into_owned(),
        ),
        _ => (IconName::GitBranch, t!("timeline.definitions").into_owned()),
    }
}

fn menu_item(
    owner: &WeakEntity<EditorView>,
    token: EditingContextToken,
    id: String,
    label: String,
    icon: IconName,
    to: Destination,
) -> PopupMenuItem {
    let owner = owner.clone();
    PopupMenuItem::element(move |_, _| {
        div()
            .id(SharedString::from(id.clone()))
            .test_support()
            .flex()
            .items_center()
            .gap_2()
            .child(Icon::new(icon.clone()).small())
            .child(label.clone())
    })
    .on_click(move |_, w, cx| to.open(&owner, token, w, cx))
}

pub(super) fn motion_uses_menu(
    menu: PopupMenu,
    owner: &WeakEntity<EditorView>,
    token: EditingContextToken,
    definition: &str,
    cx: &App,
) -> PopupMenu {
    let mut menu = compact::menu(menu).scrollable(true);
    let Some(host) = owner.upgrade() else {
        return menu;
    };
    let editor = &host.read(cx).editor;
    let Some(doc) = editor
        .document()
        .filter(|_| editor.editing_context_token_valid(token))
    else {
        return menu;
    };
    let index = doc.asset_index();
    let mut seen = std::collections::HashSet::new();
    menu = menu.label(t!("editor.asset_uses").into_owned());
    for (i, link) in index.paths(definition, 0, 32).into_iter().enumerate() {
        for (j, (host, name)) in link.destinations().enumerate() {
            let name = if matches!(host, AssetHost::Character) {
                t!("timeline.character").into_owned()
            } else {
                name.to_string()
            };
            let label = format!("{} › {}", name, link.path.join(" › "));
            if matches!(host, AssetHost::Unknown | AssetHost::Character) {
                menu = menu.label(label);
                continue;
            }
            let key = match host {
                AssetHost::Asset(AssetKey::Motion(m)) if seen.insert(m.clip_id.clone()) => {
                    format!("motion-entry-{}", m.clip_id)
                }
                _ => format!("function-use-{i}-{j}"),
            };
            menu = menu.item(menu_item(
                owner,
                token,
                key,
                label,
                IconName::Link,
                Destination::Follow(host.clone(), link.path[0].clone()),
            ));
        }
    }
    menu.item(menu_item(
        owner,
        token,
        "browse-uses".into(),
        t!("editor.asset_browse").into_owned(),
        IconName::FolderOpen,
        Destination::Browse,
    ))
}

impl FunctionEditor {
    pub(super) fn start_view(&self, target: EditTarget, cx: &App) -> AnyElement {
        let hint = match target {
            EditTarget::Setup | EditTarget::ChooseFunction => t!("timeline.choose_function"),
            EditTarget::SetupWeights => t!("timeline.setup_weights"),
            EditTarget::Unavailable => t!("timeline.call_stale"),
            _ => t!("timeline.empty"),
        };
        let mut body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .px_3()
            .text_color(cx.theme().muted_foreground)
            .child(
                div()
                    .id("function-start-hint")
                    .test_support()
                    .min_w_0()
                    .text_center()
                    .whitespace_normal()
                    .child(hint),
            );
        if matches!(
            target,
            EditTarget::Setup | EditTarget::ChooseFunction | EditTarget::Unavailable
        ) && let Some(host) = self.owner.upgrade()
            && let Some(token) = host.read(cx).editor.editing_context_token()
        {
            let mut options = div()
                .id("function-start")
                .test_support()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1();
            for (key, title, icon, to) in [
                (
                    "start-assets",
                    t!("editor.asset_browse"),
                    IconName::FolderOpen,
                    Destination::Browse,
                ),
                (
                    "start-parameters",
                    t!("editor.parameters"),
                    IconName::SlidersHorizontal,
                    Destination::Parameters,
                ),
                (
                    "start-new-motion",
                    t!("timeline.new_motion"),
                    IconName::Plus,
                    Destination::CreateMotion,
                ),
            ] {
                let owner = self.owner.clone();
                options = options.child(
                    compact::button(Button::new(key))
                        .ghost()
                        .icon(icon)
                        .label(title)
                        .on_click(move |_, w, cx| to.open(&owner, token, w, cx)),
                );
            }
            body = body.child(options);
        }
        body.into_any_element()
    }

    pub(super) fn function_tabs(&mut self, cx: &App) -> AnyElement {
        let Some(host) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let editor = &host.read(cx).editor;
        let Some(token) = editor.editing_context_token() else {
            return div().into_any_element();
        };
        let tabs = editor.function_tabs();
        let nav = div()
            .flex()
            .items_center()
            .w_full()
            .h_full()
            .flex_shrink_0()
            .min_w_0()
            .pl_1()
            .gap_1();
        let active = tabs.iter().position(|tab| tab.active);
        let selected = active.map(|i| tabs[i].definition.clone());
        if self.revealed_tab != selected {
            self.revealed_tab = selected;
            if let Some(i) = active {
                self.tab_scroll.scroll_to_item(i);
            }
        }
        let mut strip = div()
            .id("function-tabs")
            .test_support()
            .role(Role::TabList)
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll);
        for tab in tabs {
            let key = tab.definition;
            let owner = self.owner.clone();
            let close = self.owner.clone();
            let to = Destination::Tab(key.clone());
            let dismiss = Destination::Close(key.clone());
            let middle = dismiss.clone();
            let middle_owner = self.owner.clone();
            let (icon, section) = kind(tab.target);
            let tip = format!("{section} · {}", tab.name);
            let active = tab.active;
            let ink = if !tab.valid {
                cx.theme().danger
            } else if active {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            };
            let hover = cx.theme().foreground.opacity(0.06);
            strip = strip.child(
                div()
                    .on_mouse_down(MouseButton::Middle, move |_, w, cx| {
                        cx.stop_propagation();
                        middle.open(&middle_owner, token, w, cx);
                    })
                    .flex()
                    .items_center()
                    .h_full()
                    .flex_shrink_0()
                    .pr_1()
                    .relative()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .when(active, |d| {
                        d.bg(ink.opacity(0.11)).border_color(ink.opacity(0.)).child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(px(2.))
                                .bg(ink),
                        )
                    })
                    .when(!active, |d| d.hover(move |s| s.bg(hover)))
                    .child(
                        div()
                            .id(SharedString::from(format!("function-tab-{key}")))
                            .test_support()
                            .role(Role::Tab)
                            .aria_label(tab.name.clone())
                            .aria_selected(active)
                            .flex()
                            .items_center()
                            .gap_2()
                            .h_full()
                            .pl_3()
                            .pr_2()
                            .text_color(ink)
                            .child(
                                Icon::new(if tab.valid {
                                    icon
                                } else {
                                    IconName::TriangleAlert
                                })
                                .small(),
                            )
                            .child(
                                div()
                                    .max_w(compact::rem(148.))
                                    .truncate()
                                    .when(active, |d| d.text_color(cx.theme().foreground))
                                    .child(tab.name),
                            )
                            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                            .when(tab.valid, |d| {
                                d.cursor_pointer()
                                    .on_click(move |_, w, cx| to.open(&owner, token, w, cx))
                            }),
                    )
                    .child(
                        compact::header_button(Button::new(SharedString::from(format!(
                            "function-close-{key}"
                        ))))
                        .ghost()
                        .icon(Icon::new(IconName::X).xsmall())
                        .accessibility_label(t!("timeline.close_function").into_owned())
                        .tooltip(t!("timeline.close_function"))
                        .on_click(move |_, w, cx| dismiss.open(&close, token, w, cx)),
                    ),
            );
        }
        nav.child(strip).into_any_element()
    }

    pub(super) fn source_bar(&self, context: Option<AnyElement>, cx: &App) -> Option<AnyElement> {
        let host = self.owner.upgrade()?;
        let editor = &host.read(cx).editor;
        let token = editor.editing_context_token()?;
        let tabs = editor.function_tabs();
        if context.is_none()
            && !editor.can_return_to_function_source()
            && editor.function_sample_time().is_none()
        {
            return None;
        }
        let mut nav = div()
            .id("function-source-bar")
            .test_support()
            .w_full()
            .flex()
            .items_center()
            .overflow_x_scroll()
            .flex_shrink_0()
            .h(compact::rem(24.))
            .gap_1()
            .px_1()
            .bg(cx.theme().background)
            .border_b_1()
            .border_color(cx.theme().border);
        if editor.can_return_to_function_source() && editor.motion_caller().is_none() {
            let owner = self.owner.clone();
            nav = nav.child(
                compact::header_button(Button::new("function-source-return"))
                    .ghost()
                    .icon(IconName::ChevronLeft)
                    .tooltip(t!("timeline.source_return"))
                    .accessibility_label(t!("timeline.source_return").into_owned())
                    .on_click(move |_, w, cx| {
                        Destination::ReturnToSource.open(&owner, token, w, cx)
                    }),
            );
        } else if let Some((definition, name, time, fps)) = editor.motion_caller()
            && tabs.iter().any(|t| t.valid && t.definition == definition)
        {
            let owner = self.owner.clone();
            let to = if editor.can_return_to_function_source() {
                Destination::ReturnToSource
            } else {
                Destination::Tab(definition)
            };
            let label = format!(
                "{name} {} {}",
                axis::frame_label(time, fps),
                t!("timeline.frames_label")
            );
            nav = nav.child(
                compact::header_button(Button::new("function-back"))
                    .ghost()
                    .icon(IconName::ChevronLeft)
                    .tooltip(label.clone())
                    .accessibility_label(format!("{} {label}", t!("timeline.call_back")))
                    .when(!self.header_tiny, |b| b.label(label))
                    .on_click(move |_, w, cx| to.open(&owner, token, w, cx)),
            );
        }
        nav = nav.children(context);
        if editor.edit_target() == EditTarget::Motion
            && let Some(sample) = editor.function_sample_time()
        {
            let owner = self.owner.clone();
            nav = nav.child(
                compact::button(Button::new("function-return-sample"))
                    .ghost()
                    .disabled(
                        editor
                            .animation()
                            .is_none_or(|a| a.playing || a.edit_time == sample),
                    )
                    .icon(IconName::RotateCcw)
                    .tooltip(t!("timeline.return_sample"))
                    .accessibility_label(t!("timeline.return_sample").into_owned())
                    .when(!self.header_compact, |b| {
                        b.label(t!("timeline.return_sample"))
                    })
                    .on_click(move |_, w, cx| {
                        Destination::Sample(sample).open(&owner, token, w, cx)
                    }),
            );
        }

        Some(nav.into_any_element())
    }
}
