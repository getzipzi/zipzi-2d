//! Compact relation rows and the shared inspector identity header.
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable,
    button::{Button, ButtonRounded, ButtonVariants},
    tooltip::Tooltip,
};
use zipzi_editor_core::Document;

use crate::panels::toolbar::{PanelToolbar, PanelToolbarSearch};
use gpui_kit::component::{
    Selectable,
    input::{InputEvent, InputState},
};

pub(super) struct RelationsPanel {
    pub(super) indirect: bool,
    pin: Option<(DocumentId, ObjectRef)>,
    search: Entity<InputState>,
    _events: Subscription,
}
impl RelationsPanel {
    pub(super) fn new(window: &mut Window, cx: &mut Context<DocumentPanel>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let events = cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        Self {
            indirect: false,
            pin: None,
            search,
            _events: events,
        }
    }
}

impl DocumentPanel {
    pub(super) fn relations(
        &mut self,
        doc: &Document,
        document: DocumentId,
        cx: &Context<Self>,
    ) -> AnyElement {
        let root = div()
            .id("Relations-panel")
            .test_support()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(compact::rem(compact::BODY))
            .track_focus(&self.focus);
        let inspected = self
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).editor.active_inspection())
            .and_then(|inspection| inspection.object());
        let index = doc.object_index();
        let state = self.content.relations();
        if state
            .pin
            .as_ref()
            .is_some_and(|(d, o)| *d != document || index.get(o).is_none())
        {
            state.pin = None;
        }
        let pinned = state.pin.is_some();
        let inspected = state.pin.as_ref().map(|(_, o)| o.clone()).or(inspected);
        let Some(inspected) = inspected.as_ref() else {
            return root
                .child(
                    div()
                        .p(compact::rem(compact::PADDING))
                        .text_color(cx.theme().muted_foreground)
                        .child(t!("editor.choose_object")),
                )
                .into_any_element();
        };
        if self.location.as_ref() == Some(&(document, inspected.clone())) {
            self.scroll.scroll_to_item(0);
            self.location = None;
        } else if self
            .location
            .as_ref()
            .is_some_and(|(id, _)| *id != document)
        {
            self.location = None;
        }
        let selected = inspected.clone();
        let search = state.search.read(cx).value().trim().to_lowercase();
        let matches = |o: &ObjectRef| {
            search.is_empty()
                || index.name(o).to_lowercase().contains(&search)
                || o.id.to_lowercase().contains(&search)
        };
        let toolbar = PanelToolbar::new("relations-tools")
            .search(
                PanelToolbarSearch::new(&state.search)
                    .id("relations-search")
                    .label(t!("timeline.search").into_owned()),
            )
            .trailing_control(
                compact::header_button(Button::new("relations-pin"))
                    .icon(if pinned {
                        IconName::Lock
                    } else {
                        IconName::LockOpen
                    })
                    .selected(pinned)
                    .toggled(pinned)
                    .tooltip(if pinned {
                        t!("editor.unlock_inspection")
                    } else {
                        t!("editor.lock_inspection")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let state = this.content.relations();
                        state.pin = if pinned {
                            None
                        } else {
                            Some((document, selected.clone()))
                        };
                        cx.notify();
                    })),
            );
        let mut rows = div()
            .id("Relations-body")
            .test_support()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for incoming in [false, true] {
            let relations: Vec<_> = if incoming {
                index.incoming(inspected).collect()
            } else {
                index.outgoing(inspected).collect()
            };
            for relation in relations {
                let target = if incoming {
                    &relation.source
                } else {
                    &relation.target
                };
                if !matches(target)
                    && !relation.detail.to_lowercase().contains(&search)
                    && !relation
                        .kind
                        .label(incoming)
                        .to_lowercase()
                        .contains(&search)
                {
                    continue;
                }
                rows = rows.child(self.relation_row(
                    doc,
                    target,
                    relation.kind.label(incoming).into(),
                    &relation.detail,
                    document,
                    cx,
                ));
            }
        }
        let paths: Vec<_> = index
            .influences_for(inspected)
            .into_iter()
            .filter(|path| path.path.iter().any(&matches))
            .collect();
        let influences = format!("{} · {}", t!("editor.indirect_influences"), paths.len());
        rows = rows.child(
            Button::new("relations-indirect-toggle")
                .rounded(ButtonRounded::None)
                .ghost()
                .xsmall()
                .h(compact::rem(compact::ROW))
                .w_full()
                .px(compact::rem(compact::PADDING))
                .justify_start()
                .accessibility_label(influences.clone())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(compact::rem(compact::PADDING))
                        .child(
                            Icon::new(if self.content.relations().indirect {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall(),
                        )
                        .child(div().min_w_0().truncate().child(influences)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let state = this.content.relations();
                    state.indirect = !state.indirect;
                    cx.notify();
                })),
        );
        if self.content.relations().indirect || !search.is_empty() {
            for path in paths {
                for (i, target) in path.path.iter().enumerate() {
                    rows = rows.child(self.relation_row(
                        doc,
                        target,
                        format!("{} →", i + 1),
                        "",
                        document,
                        cx,
                    ));
                }
            }
        }
        let title = crate::ui::object_identity::render("relations", doc, inspected, cx);
        root.child(toolbar)
            .child(self.metadata_menu(title, document, inspected, cx))
            .child(compact::scroll_frame(rows, &self.scroll))
            .into_any_element()
    }

    fn metadata_menu(
        &self,
        element: AnyElement,
        document: DocumentId,
        object: &ObjectRef,
        cx: &App,
    ) -> AnyElement {
        if object.kind.is_reference_metadata()
            && self.owner.upgrade().is_some_and(|owner| {
                owner.read(cx).editor.editing_context()
                    == Some(zipzi_editor_core::EditingContext::Modeling)
            })
        {
            return div()
                .child(element)
                .context_menu(clipboard_menu(self.owner.clone(), document, object.clone()))
                .into_any_element();
        }
        element
    }

    fn relation_row(
        &mut self,
        doc: &Document,
        target: &ObjectRef,
        label: String,
        detail: &str,
        document: DocumentId,
        cx: &Context<Self>,
    ) -> AnyElement {
        let index = doc.object_index();
        let name = index.name(target).to_owned();
        let kind = (crate::properties::provider(target.kind).type_name)(doc, target);
        let info = index.get(target);
        let diagnostic = info.and_then(|info| info.diagnostic.as_ref());
        let disabled = info.is_some_and(|info| info.enabled == Some(false));
        let mut tooltip = format!("{label}: {name} · {kind}");
        for text in [
            Some(detail),
            disabled
                .then(|| t!("editor.object_disabled").into_owned())
                .as_deref(),
            diagnostic.map(String::as_str),
        ]
        .into_iter()
        .flatten()
        .filter(|text| !text.is_empty())
        {
            tooltip.push('\n');
            tooltip.push_str(text);
        }
        let navigate = target.clone();
        self.row_sequence += 1;
        let element = div()
            .id(SharedString::from(format!(
                "relation-row-{}",
                self.row_sequence
            )))
            .rounded_none()
            .test_support()
            .w_full()
            .h(compact::rem(compact::ROW))
            .min_w_0()
            .px(compact::rem(compact::PADDING))
            .flex()
            .items_center()
            .gap(compact::rem(compact::PADDING))
            .overflow_hidden()
            .whitespace_nowrap()
            .hover(|style| style.bg(cx.theme().muted))
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .child(
                div()
                    .w(compact::rem(110.))
                    .flex_shrink_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(disabled, |name| {
                        name.text_color(cx.theme().muted_foreground)
                    })
                    .child(name),
            )
            .child(
                div()
                    .max_w(compact::rem(80.))
                    .flex_shrink_0()
                    .truncate()
                    .text_size(compact::rem(compact::CAPTION))
                    .text_color(cx.theme().muted_foreground)
                    .child(kind),
            )
            .when(diagnostic.is_some(), |row| {
                row.child(
                    Icon::new(IconName::TriangleAlert)
                        .xsmall()
                        .text_color(cx.theme().yellow),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.run(
                    document,
                    EditorCommand::Navigate(navigate.clone()),
                    window,
                    cx,
                )
            }))
            .into_any_element();
        self.metadata_menu(element, document, target, cx)
    }
}
