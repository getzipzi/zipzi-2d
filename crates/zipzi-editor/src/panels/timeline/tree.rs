//! The fixed item column is shared by motion tracks and parameter tracks.
//! Selection and key editing stay with the source that owns the row.
use super::*;
use crate::ui::object_reference;
use gpui_kit::base::ObservedElement;
use zipzi_editor_core::{ObjectKind, ParameterRowId};

pub(super) const ROW: f32 = 24.;
pub(super) const INLINE_CURVE_HEIGHT: f32 = 60.;
const INDENT: f32 = 12.;
const VALUE_WIDTH: f32 = 62.;

/// Motion has a separate graph beside a list of compact rows. An inline
/// plot shares its horizontal space with the same item column.
#[derive(Clone, Copy)]
pub(super) struct RowLayout {
    width: Pixels,
    share: f32,
    pub border: Hsla,
    rail: Hsla,
}

impl RowLayout {
    pub(super) fn new(panel: &FunctionEditor, cx: &App) -> Self {
        Self {
            width: panel.item_column_width(),
            share: panel.item_column_max_share(),
            border: cx.theme().border,
            rail: cx.theme().foreground.opacity(0.025),
        }
    }

    pub(super) fn frame(&self, controls: AnyElement, plot: Option<AnyElement>) -> Div {
        let column = div()
            .h_full()
            .bg(self.rail)
            .border_r_1()
            .border_color(self.border)
            .when(plot.is_some(), |col| {
                col.w(self.width).max_w(relative(self.share))
            })
            .when(plot.is_none(), |col| col.w_full())
            .flex_shrink_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .child(controls);
        div()
            .size_full()
            .border_b_1()
            .border_color(self.border)
            .flex()
            .items_center()
            .child(column)
            .children(plot)
    }
}

/// Both projections supply content and commands. Only the track owns its plot
/// and vertical position. The value and diamond stay anchored to the right.
pub(super) struct PropertyRow {
    prefix: &'static str,
    id: String,
    name: String,
    depth: usize,
    selected: bool,
    preview: Option<(Div, bool)>,
    object: Option<ObjectKind>,
    pub unkeyed: bool,
    pub disclosure: Option<Button>,
    pub color: Option<Hsla>,
    pub detail: Option<String>,
    pub actions: Vec<AnyElement>,
    pub value: Option<AnyElement>,
    pub key: Option<Button>,
}

impl PropertyRow {
    pub(super) fn timeline(
        id: &TimelineRowId,
        name: String,
        depth: usize,
        selected: bool,
        preview: Option<(Div, bool)>,
    ) -> Self {
        let mut row = Self::new(
            "timeline",
            format!("{id:?}"),
            name,
            depth,
            selected,
            preview,
        );
        if let TimelineRowId::Object(object) = id {
            row.object = Some(object.kind);
        }
        row
    }

    pub(super) fn parameter(
        id: &ParameterRowId,
        name: String,
        selected: bool,
        preview: Option<(Div, bool)>,
    ) -> Self {
        let (prefix, id) = match id {
            ParameterRowId::Grid(binding) => ("axis", binding),
            ParameterRowId::Property { application, .. } => ("property", application),
        };
        Self::new(prefix, id.clone(), name, 1, selected, preview)
    }

    fn new(
        prefix: &'static str,
        id: String,
        name: String,
        depth: usize,
        selected: bool,
        preview: Option<(Div, bool)>,
    ) -> Self {
        Self {
            prefix,
            id,
            name,
            depth,
            selected,
            preview,
            object: None,
            unkeyed: false,
            disclosure: None,
            color: None,
            detail: None,
            actions: vec![],
            value: None,
            key: None,
        }
    }

    pub(super) fn render(
        self,
        mode: TimelineDisplayMode,
        cx: &App,
        select: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> ObservedElement<Stateful<Div>> {
        let (prefix, id) = (self.prefix, self.id);
        let mut line = div()
            .id(SharedString::from(format!("{prefix}-row-{id}")))
            .test_support()
            .aria_selected(self.selected)
            .size_full()
            .flex()
            .items_center()
            .gap_1()
            .pr_1()
            .when(self.selected, |e| e.bg(cx.theme().primary.opacity(0.18)));
        let indent = self.depth as f32 * INDENT;
        let muted = self.preview.as_ref().is_some_and(|(_, excluded)| *excluded);
        line = match self.preview {
            Some((column, _)) => line.child(column.mr(compact::rem(indent))),
            None => line.pl(compact::rem(6. + indent)),
        };
        let curves = mode == TimelineDisplayMode::Curves;
        let label = div()
            .when(muted, |label| label.opacity(0.45))
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .text_xs()
            .when(curves, |title| title.line_height(compact::rem(12.)))
            .when_some(self.color, |title, color| title.text_color(color))
            .child(self.name);
        let label = match self.object {
            Some(kind) => div()
                .flex()
                .items_center()
                .gap_1()
                .child(object_reference::prefix(kind))
                .child(label)
                .when(self.unkeyed, |label| {
                    label.child(
                        div()
                            .flex_shrink_0()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("timeline.object_no_keys")),
                    )
                }),
            None => label,
        };
        let title = div()
            .id(SharedString::from(format!("{prefix}-label-{id}")))
            .test_support()
            .h_full()
            .justify_center()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(label)
            .when_some(self.detail.filter(|_| curves), |title, text| {
                title.child(
                    div()
                        .text_size(compact::rem(9.))
                        .line_height(compact::rem(10.))
                        .text_color(cx.theme().muted_foreground)
                        .child(text),
                )
            })
            .on_mouse_down(MouseButton::Left, select);
        line.children(self.disclosure)
            .child(title)
            .children(self.actions)
            .when_some(self.value, |line, value| {
                line.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .w(compact::rem(VALUE_WIDTH))
                        .flex_shrink_0()
                        .child(value),
                )
            })
            .children(self.key)
    }
}

pub(super) fn disclosure(id: String, expanded: bool) -> Button {
    Button::new(SharedString::from(id))
        .ghost()
        .xsmall()
        .icon(if expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        })
}

impl FunctionEditor {
    pub(super) fn row_name(id: &TimelineRowId, name: &str) -> String {
        match id {
            TimelineRowId::Group(None) => t!("parameter.ungrouped").into_owned(),
            TimelineRowId::Category(TimelineCategory::Model) => t!("timeline.model").into_owned(),
            TimelineRowId::Category(TimelineCategory::Parts) => t!("timeline.parts").into_owned(),
            TimelineRowId::Category(TimelineCategory::Skeletal) => {
                t!("timeline.skeleton").into_owned()
            }
            TimelineRowId::Category(TimelineCategory::MeshDeforms) => {
                t!("timeline.mesh_deforms").into_owned()
            }
            TimelineRowId::Category(TimelineCategory::Unresolved) => {
                t!("timeline.unresolved").into_owned()
            }
            TimelineRowId::Parameters => t!("editor.parameters").into_owned(),
            TimelineRowId::Events => t!("timeline.events").into_owned(),
            _ => name.to_owned(),
        }
    }

    pub(super) fn toggle_group(&mut self, id: TimelineRowId, cx: &mut Context<Self>) {
        self.parameter_review = None;
        self.change_view(
            move |view| {
                if !view.collapsed.remove(&id) {
                    view.collapsed.insert(id);
                }
            },
            cx,
        );
    }

    pub(super) fn tree_toggle(&self, id: &TimelineRowId, cx: &Context<Self>) -> Button {
        let expanded = !self.view.search.trim().is_empty() || !self.view.collapsed.contains(id);
        let id = id.clone();
        disclosure(format!("timeline-toggle-{id:?}"), expanded).on_click(cx.listener(
            move |this, _, window, cx| {
                if this.allowed(window, cx) {
                    this.toggle_group(id.clone(), cx);
                }
            },
        ))
    }
}
