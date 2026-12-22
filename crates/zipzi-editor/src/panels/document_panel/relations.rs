//! Compact relation rows and the shared inspector identity header.
mod tree;
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable,
    button::{Button, ButtonVariants},
    tooltip::Tooltip,
};
use std::collections::HashSet;
use zipzi_editor_core::Document;
use zipzi_editor_core::{
    AssetHost, ReferenceIndex, ReferenceNode as Node, ReferenceRole, ReferenceRow,
};

use crate::panels::toolbar::{PanelToolbar, PanelToolbarSearch};
use gpui_kit::component::{
    Selectable,
    input::{InputEvent, InputState},
};

pub(super) struct RelationsPanel {
    collapsed: [bool; 2],
    expanded: HashSet<(bool, Vec<Node>)>,
    target: Option<(DocumentId, Node)>,
    pin: Option<(DocumentId, Node)>,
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
            collapsed: [false; 2],
            expanded: Default::default(),
            target: None,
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
        let refs = doc.references();
        let state = self.content.relations();
        if state
            .pin
            .as_ref()
            .is_some_and(|(d, node)| *d != document || !refs.valid(node))
        {
            state.pin = None;
        }
        let pinned = state.pin.is_some();
        let active = self
            .owner
            .upgrade()
            .and_then(|o| o.read(cx).editor.active_asset());
        let selected =
            state
                .pin
                .as_ref()
                .map(|(_, node)| node.clone())
                .or_else(|| match inspected {
                    Some(o) if o.kind != ObjectKind::Document => Some(Node::Object(o)),
                    other => active
                        .as_ref()
                        .map(Node::from)
                        .or_else(|| other.map(Node::Object)),
                });
        let target = selected.clone().map(|n| (document, n));
        if state.target != target || self.location.is_some() {
            state.target = target;
            state.expanded.clear();
            self.scroll.scroll_to_item(0);
            self.location = None;
        }
        let Some(subject) = selected else {
            return root
                .child(div().p_2().child(t!("editor.choose_object")))
                .into_any_element();
        };
        let selected = subject.clone();
        let search = state.search.read(cx).value().trim().to_lowercase();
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
                        state.pin = (!pinned).then(|| (document, selected.clone()));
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
            let direction = if incoming { "in" } else { "out" };
            let name = if incoming {
                t!("editor.asset_incoming")
            } else {
                t!("editor.asset_outgoing")
            };
            let collapsed = self.content.relations().collapsed[incoming as usize];
            let mut items = Vec::new();
            self.branch(
                doc,
                &refs,
                &subject,
                incoming,
                &mut vec![subject.clone()],
                direction,
                &search,
                &mut items,
                cx,
            );
            let n = items.iter().filter(|(depth, _)| *depth == 0).count();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("relations-{direction}")))
                    .test_support()
                    .role(Role::Button)
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .h(compact::rem(compact::ROW))
                    .w_full()
                    .cursor_pointer()
                    .bg(cx.theme().muted)
                    .hover(|s| s.bg(cx.theme().muted_foreground.opacity(0.15)))
                    .child(
                        Icon::new(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .xsmall(),
                    )
                    .child(div().flex_1().child(name))
                    .child(
                        div()
                            .pr_1()
                            .text_color(cx.theme().muted_foreground)
                            .child(n.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.content.relations().collapsed[incoming as usize] = !collapsed;
                        cx.notify()
                    })),
            );
            if !collapsed {
                rows = rows.children(items.into_iter().map(|(_, row)| row));
            }
        }
        if refs.assets.query_failed() {
            rows = rows.child(t!("editor.asset_failed"));
        }
        let title = match &subject {
            Node::Object(o) => self.metadata_menu(
                crate::ui::object_identity::render("relations", doc, o, cx),
                document,
                o,
                cx,
            ),
            _ => div()
                .id("relations-asset")
                .test_support()
                .px_2()
                .child(refs.name(&subject))
                .into_any_element(),
        };
        root.child(toolbar)
            .child(title)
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
}
