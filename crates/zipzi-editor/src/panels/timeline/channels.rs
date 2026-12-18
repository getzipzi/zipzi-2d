//! The panel has one vertical camera. Function rows occupy its first span,
//! followed by the cached motion tracks, when the definition has a player.
//! Build only the visible grid cells and never clone the motion track table.
use super::*;
use crate::ui::keyframe_mark::KeyframeMark;
use gpui_kit::{
    base::StyledExt as _,
    component::{Icon, button::ButtonCustomVariant},
};
use zipzi_editor_core::EditTarget;

// Channel commands, keyed values and source navigation have different roles.
pub(super) fn action_button(button: Button, icon: IconName) -> Button {
    compact::button(button).ghost().icon(icon).flex_shrink_0()
}

pub(super) fn source_button(button: Button) -> Button {
    action_button(button, IconName::GitBranch)
        .label(t!("timeline.open_source"))
        .tooltip(t!("timeline.open_source_hint"))
}

/// Open a nested definition with the same affordances in all three views.
pub(super) fn source_controls(
    name: &str,
    label_id: String,
    button_id: String,
    ports: Option<AnyElement>,
    open: impl Fn(&mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> (AnyElement, Div) {
    let double_click = open.clone();
    let label = div()
        .id(SharedString::from(label_id))
        .test_support()
        .flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .cursor_pointer()
        .child(
            Icon::new(IconName::GitBranch)
                .small()
                .text_color(cx.theme().primary),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_semibold()
                .child(name.to_owned()),
        )
        .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
            if ev.click_count == 2 {
                double_click(w, cx);
            }
        });
    let actions = control_functions::grid_row(30.)
        .gap_1()
        .child(
            action_button(
                Button::new(SharedString::from(button_id)),
                IconName::GitBranch,
            )
            .tooltip(t!("timeline.open_source_hint"))
            .accessibility_label(t!("timeline.open_source").into_owned())
            .on_click(move |_, w, cx| open(w, cx)),
        )
        .children(ports);
    (label.into_any_element(), actions)
}

pub(super) fn value_button(button: Button, label: String, keyed: bool, cx: &App) -> Button {
    let ink = cx.theme().primary;
    compact::button(button)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(ink.opacity(0.12))
                .foreground(ink)
                .hover(ink.opacity(0.22))
                .active(ink.opacity(0.32)),
        )
        .icon(KeyframeMark::from(Some(keyed)).icon())
        .label(label)
        .flex_shrink_0()
}

pub(super) struct Channels {
    pub inspector: bool,
    pub context: Option<AnyElement>,
    pub add: Option<AnyElement>,
    pub add_actions: Option<AnyElement>,
    pub tools: Vec<AnyElement>,
    pub rows: Vec<AnyElement>,
    pub height: f32,
    filter: String,
    scale: f32,
    visible: std::ops::Range<f32>,
    width: Pixels,
    share: f32,
    curve_height: f32,
    border: Hsla,
    rail: Hsla,
}

impl Channels {
    pub fn new(panel: &FunctionEditor, cx: &App) -> Self {
        let start = panel.view.scroll as f32;
        Self {
            border: cx.theme().border,
            rail: cx.theme().foreground.opacity(0.025),
            inspector: false,
            context: None,
            add: None,
            add_actions: None,
            tools: vec![],
            rows: vec![],
            height: 0.,
            filter: panel.view.search.trim().to_lowercase(),
            scale: panel.ui_scale,
            visible: (start - panel.body_height).max(0.)..start + panel.body_height.max(300.),
            width: panel.item_column_width(),
            share: panel.item_column_max_share(),
            curve_height: if panel.view.mode == TimelineDisplayMode::Curves {
                if panel.numeric(cx) { 60. } else { 78. }
            } else if panel.numeric(cx) {
                36.
            } else {
                ROW
            },
        }
    }

    pub fn tool(&mut self, element: impl IntoElement) {
        if !self.inspector {
            self.tools.push(element.into_any_element());
        }
    }

    pub(super) fn matches(&self, label: &str) -> bool {
        self.filter.is_empty() || label.to_lowercase().contains(&self.filter)
    }

    fn reserve(&mut self, label: &str, height: f32) -> Option<f32> {
        if self.inspector || !self.matches(label) {
            return None;
        }
        let top = self.height;
        self.height += height * self.scale;
        (self.height >= self.visible.start && top < self.visible.end).then_some(top)
    }

    pub fn push(&mut self, label: &str, height: f32, element: impl IntoElement) {
        self.row(label, height, || element);
    }

    pub fn row<E: IntoElement>(&mut self, label: &str, height: f32, build: impl FnOnce() -> E) {
        let Some(top) = self.reserve(label, height) else {
            return;
        };
        self.rows.push(
            div()
                .absolute()
                .top(px(top))
                .h(px(height * self.scale))
                .w_full()
                .overflow_hidden()
                .child(build())
                .into_any_element(),
        );
    }

    /// Configuration belongs to the inspector. Only axis-aligned tracks reserve
    /// space below the ruler.
    pub fn properties(
        &mut self,
        id: &str,
        label: &str,
        name: impl IntoElement,
        actions: impl IntoElement,
    ) {
        if !self.inspector {
            return;
        }
        let scroll = SharedString::from(format!("function-properties-{id}"));
        self.rows.push(
            div()
                .w_full()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .border_b_1()
                .border_color(self.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(compact::rem(22.))
                        .px_2()
                        .overflow_hidden()
                        .child(name),
                )
                .child(
                    div()
                        .id(scroll)
                        .aria_label(label.to_owned())
                        .w_full()
                        .flex()
                        .items_center()
                        .overflow_x_scroll()
                        .child(actions),
                )
                .into_any_element(),
        );
    }

    pub fn track(
        &mut self,
        label: &str,
        controls: impl IntoElement,
        plot: impl FnOnce() -> AnyElement,
    ) {
        let width = self.width;
        let share = self.share;
        let (border, rail) = (self.border, self.rail);
        self.row(label, self.curve_height, || {
            div()
                .size_full()
                .border_b_1()
                .border_color(border)
                .flex()
                .items_center()
                .child(
                    div()
                        .h_full()
                        .bg(rail)
                        .border_r_1()
                        .border_color(border)
                        .w(width)
                        .max_w(relative(share))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .child(controls),
                )
                .child(plot())
        });
    }
}

impl FunctionEditor {
    pub(super) fn numeric(&self, cx: &App) -> bool {
        self.owner.upgrade().is_some_and(|h| {
            matches!(
                h.read(cx).editor.edit_target(),
                EditTarget::Character | EditTarget::Definition
            )
        })
    }
    pub(super) fn input_range(&self, left: f64, span: f64, cx: &App) -> (f64, f64) {
        if self.numeric(cx)
            && let Some(axis) = &self.axis
        {
            return axis.visible_range(left, span);
        }
        let left = left.max(0.);
        (left, left + span)
    }
}

impl FunctionEditor {
    pub(crate) fn drive_inspector(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let host = self.owner.upgrade()?;
        let editor = &host.read(cx).editor;
        let mut cards = Channels::new(self, cx);
        cards.inspector = true;
        match editor.edit_target() {
            EditTarget::Character => {
                let id = editor.active_id()?;
                let axis = editor.document()?.parameter_timeline()?;
                self.control_rows(&mut cards, id, &axis, cx)?;
            }
            EditTarget::Definition => {
                let view = editor.definition_view()?.clone();
                self.definition_channels(&mut cards, &view, cx);
            }
            EditTarget::Motion => {
                let model = editor.document()?.skeletal_document();
                if model.function_catalog().is_empty() {
                    return None;
                }
                let projection = editor.timeline_projection()?;
                let address = calls::Address {
                    parameter_source: None,
                    target: editor.inspection_context_token()?,
                    document: editor.active_id()?,
                    revision: model.content_id(),
                    view: projection.context.clone().into(),
                    at: editor.animation()?.edit_time,
                };
                for edge in model.function_calls(&projection.clip_id) {
                    if model.function_program().and_then(|p|p.definition(&edge.function_id)).is_some_and(|d|matches!(d, zipzi_core::function::FunctionDef::Composite(c) if c.inputs.iter().any(|p|p.domain.unit() == zipzi_core::function::Unit::Seconds))) {continue;}
                    let Some(template) = model.function_catalog().get(&edge.function_id) else {
                        continue;
                    };
                    let (label, actions) = source_controls(
                        &template.name,
                        format!("function-label-{}", edge.id),
                        format!("function-open-{}", edge.id),
                        self.port_controls(&model, &address, edge, self.can_edit(cx)),
                        address.open_definition(self.owner.clone(), edge.id.clone()),
                        cx,
                    );
                    cards.properties(&edge.id, &template.name, label, actions);
                }
            }
            _ => return None,
        }
        if cards.rows.is_empty() {
            return None;
        }
        Some(
            div()
                .id("inspector-drivers")
                .test_support()
                .w_full()
                .min_h_0()
                .flex_shrink_0()
                .max_h(compact::rem(136.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(cards.rows)
                .into_any_element(),
        )
    }
}
