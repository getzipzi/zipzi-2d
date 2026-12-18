mod drag;
mod headers;
mod interactions;
mod keyform_glyph;
mod legend;
mod locate;
mod management;
mod selection;
mod sync;
mod view;
mod visible;
use keyform_glyph::KeyformGlyph;
pub(crate) use management::ParameterAction;
use view::ParameterRowView;
pub(super) mod grouping;
pub(super) mod row;
pub(super) mod track;
use grouping::{ListRow, ParameterLayout};
use selection::{ParameterCursor, ParameterNavigation};
use track::parameter_track;

use super::group_header;
use super::sorting::{self, SortItem, SortState};
use super::toolbar::PanelToolbar;
use crate::ui::slide_number_input::{
    SlideNumberChange, SlideNumberInput, SlideNumberOptions, format_one_decimal,
};
use crate::{EditorView, t};
use gpui_kit::assets::IconName;
use gpui_kit::base::{Slider as BaseSlider, SliderIndicator};
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dock::{BasePanel, Panel, PanelEvent},
    input::{InputEvent, InputState},
    slider::{SliderState, SliderValue},
    tooltip::Tooltip,
};
use gpui_kit::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use zipzi_editor_core::{DocumentId, EditorCommand, ObjectRef, ParameterValue, ParameterVisual};

// Group headers and parameter rows share the uniform list's measured height.
const PARAMETER_ROW_HEIGHT: f32 = group_header::GROUP_ROW_HEIGHT;
// All numeric fields cover their complete range over the same drag distance.
const PARAMETER_SLIDE_DISTANCE_PX: f64 = 400.;

struct ParameterRowModel {
    parameter: ParameterValue,
    visual: ParameterVisual,
    summary: String,
    directly_related: bool,
    indirectly_related: bool,
    depth: usize,
    controls: Option<ParameterControls>,
    input_dirty: bool,
    desired: Option<(u64, f32)>,
}

struct ParameterControls {
    slider: Entity<SliderState>,
    input: Entity<InputState>,
    number_input: Entity<SlideNumberInput>,
    view: Entity<ParameterRowView>,
    _subscriptions: [Subscription; 3],
}

struct KeyformToolbarState {
    context: Option<(DocumentId, String)>,
    add_current_reason: Option<String>,
    delete_current_reason: Option<String>,
    add_endpoints_reason: Option<String>,
    add_three_reason: Option<String>,
    delete_all_reason: Option<String>,
}

struct LinkToolbarState {
    context: Option<(DocumentId, String)>,
    linked: bool,
    reason: Option<String>,
}

impl LinkToolbarState {
    fn unavailable(reason: String) -> Self {
        Self {
            context: None,
            linked: false,
            reason: Some(reason),
        }
    }
}

impl KeyformToolbarState {
    fn unavailable(reason: String) -> Self {
        Self {
            context: None,
            add_current_reason: Some(reason.clone()),
            delete_current_reason: Some(reason.clone()),
            add_endpoints_reason: Some(reason.clone()),
            add_three_reason: Some(reason.clone()),
            delete_all_reason: Some(reason),
        }
    }
}

fn format_value(value: f32) -> String {
    if value.fract() == 0. {
        format_one_decimal(value.into())
    } else {
        value.to_string()
    }
}

fn slide_number_options(
    parameter: &ParameterValue,
    value: f32,
    disabled: bool,
) -> SlideNumberOptions {
    // Compute range proportions from the shortest authored decimal values.
    let decimal = |value: f32| value.to_string().parse::<f64>().unwrap_or(value as f64);
    SlideNumberOptions {
        value: decimal(value),
        min: decimal(parameter.minimum),
        max: decimal(parameter.maximum),
        step: 0.1,
        drag_distance: Some(PARAMETER_SLIDE_DISTANCE_PX),
        disabled,
    }
}

fn keyform_toolbar_button(
    id: &'static str,
    label: String,
    glyph: KeyformGlyph,
    action: zipzi_editor_core::ParameterKeyformAction,
    context: Option<(DocumentId, String)>,
    reason: Option<String>,
    interaction_reason: Option<String>,
    cx: &mut Context<ParametersPanel>,
) -> Button {
    let disabled = interaction_reason.is_some() || reason.is_some();
    let tip = interaction_reason
        .or(reason)
        .unwrap_or_else(|| label.clone());
    let on_click = cx.listener(move |this, _, window, cx| {
        if let Some((document, parameter)) = &context {
            this.edit_keyforms(*document, parameter, action, window, cx);
        }
    });
    crate::ui::compact::header_button(
        Button::new(id)
            .accessibility_label(label)
            .tooltip(tip)
            .disabled(disabled)
            .on_click(on_click)
            .icon(glyph),
    )
}

pub struct ParametersPanel {
    owner: WeakEntity<EditorView>,
    focus: FocusHandle,
    document_id: Option<DocumentId>,
    visual_revision: Option<zipzi_core::state::ContentId>,
    link_revision: Option<u64>,
    visual_selection: Option<Vec<ObjectRef>>,
    only_related: bool,
    collapsed_groups: HashSet<Option<String>>,
    layout: ParameterLayout,
    links: Vec<(String, String)>,
    visible_rows: Arc<[ListRow]>,
    active_rows: Vec<usize>,
    linked_values: HashMap<String, f32>,
    isolated_inputs: std::collections::HashSet<String>,
    prepared_scroll: Option<visible::ControlViewport>,
    linked_rows: HashMap<usize, (usize, usize)>,
    navigation: ParameterNavigation,
    navigation_focused: bool,
    _focus_events: Vec<Subscription>,
    rows: Vec<ParameterRowModel>,
    animation: bool,
    number_edit: Option<(
        DocumentId,
        String,
        zipzi_editor_core::TimelineCandidateIdentity,
    )>,
    rows_disabled: bool,
    owner_disabled: bool,
    scroll: UniformListScrollHandle,
    drag: drag::ParameterDragState,
    sorting: Entity<SortState>,
    _sorting_observe: Subscription,
    _observe: Subscription,
    _activation: Subscription,
}

impl ParametersPanel {
    pub fn new(owner: WeakEntity<EditorView>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            let sorting = SortState::new(owner.clone(), focus.clone(), window, cx);
            let sorting_observe = cx.observe(&sorting, |this: &mut Self, _, cx| {
                for &index in &this.active_rows {
                    if let Some(controls) = &this.rows[index].controls {
                        App::notify(cx, controls.view.entity_id());
                    }
                }
                cx.notify();
            });
            Self {
                _focus_events: vec![
                    cx.on_focus(&focus, window, |this: &mut Self, _, cx| {
                        this.navigation_focused = true;
                        this.refresh_navigation_styles(cx);
                        cx.notify();
                    }),
                    cx.on_blur(&focus, window, |this: &mut Self, window, cx| {
                        this.cancel_parameter_drag(window, cx);
                        this.navigation_focused = false;
                        this.refresh_navigation_styles(cx);
                        cx.notify();
                    }),
                ],
                focus,
                _observe: crate::invalidation::EditorInvalidation::observe_in(
                    &owner,
                    zipzi_editor_core::PanelKind::Parameters,
                    window,
                    |this, window, cx| {
                        this.sync_with_editor(window, cx);
                        cx.notify();
                    },
                    cx,
                ),
                _activation: cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                    if !window.is_window_active() {
                        this.cancel_parameter_drag(window, cx);
                    }
                }),
                owner,
                document_id: None,
                visual_revision: None,
                link_revision: None,
                visual_selection: None,
                only_related: false,
                collapsed_groups: HashSet::new(),
                layout: ParameterLayout::default(),
                links: Vec::new(),
                visible_rows: Arc::from([]),
                active_rows: Vec::new(),
                linked_values: HashMap::new(),
                isolated_inputs: Default::default(),
                prepared_scroll: None,
                linked_rows: HashMap::new(),
                navigation: ParameterNavigation::default(),
                navigation_focused: false,
                rows: Vec::new(),
                animation: false,
                number_edit: None,
                rows_disabled: false,
                owner_disabled: false,
                scroll: UniformListScrollHandle::new(),
                drag: Default::default(),
                sorting,
                _sorting_observe: sorting_observe,
            }
        })
    }

    #[cfg(any(test, feature = "benchmark"))]
    pub(crate) fn benchmark_slider_dragging(&self) -> bool {
        self.drag.active()
    }
}

#[cfg(feature = "benchmark")]
impl ParametersPanel {
    pub(crate) fn benchmark_input_dragging(&self, cx: &App) -> bool {
        if crate::benchmark::parameter_overlay::parameter_input() == "number" {
            self.rows.iter().any(|r| {
                r.controls
                    .as_ref()
                    .is_some_and(|c| c.number_input.read(cx).is_sliding())
            })
        } else {
            self.benchmark_slider_dragging()
        }
    }
    pub(crate) fn benchmark_number_input(&self, cx: &App) -> Option<Entity<SlideNumberInput>> {
        let parameter = self.benchmark_slider_parameter(cx)?;
        self.rows
            .iter()
            .find(|r| r.parameter.id == parameter.id)
            .and_then(|r| Some(r.controls.as_ref()?.number_input.clone()))
    }
    pub(crate) fn benchmark_slider(&self, cx: &App) -> Option<(Bounds<Pixels>, Point<Pixels>)> {
        let input = crate::benchmark::parameter_overlay::parameter_input();
        if input == "number" {
            let parameter = self.benchmark_slider_parameter(cx)?;
            let row = self.rows.iter().find(|r| r.parameter.id == parameter.id)?;
            let bounds = row.controls.as_ref()?.input.read(cx).input_bounds();
            return Some((bounds, bounds.center()));
        }
        if input == "pad" {
            for row in &self.rows {
                let Some(controls) = &row.controls else {
                    continue;
                };
                let Some(linked) = controls.view.read(cx).linked.as_ref() else {
                    continue;
                };
                if linked.role != view::LinkedRole::Top {
                    continue;
                }
                let bounds = track::pad_full_bounds(controls.slider.read(cx).bounds(), linked.role);
                let fraction = |p: &ParameterValue| (p.value - p.minimum) / (p.maximum - p.minimum);
                let inset = crate::ui::compact::scaled(track::PAD_VERTICAL_INSET, cx);
                let thumb = point(
                    bounds.left() + bounds.size.width * fraction(&linked.top_parameter),
                    bounds.top()
                        + inset
                        + (bounds.size.height - inset * 2.)
                            * (1. - fraction(&linked.bottom_parameter)),
                );
                return Some((bounds, thumb));
            }
            return None;
        }
        self.benchmark_track(crate::benchmark::parameter_overlay::track_parameter(), cx)
            .map(|(_, bounds, thumb)| (bounds, thumb))
    }

    pub(crate) fn benchmark_parameter_slider(
        &self,
        id: &str,
        cx: &App,
    ) -> Option<(Bounds<Pixels>, Point<Pixels>)> {
        self.benchmark_track(Some(id), cx)
            .map(|(_, bounds, thumb)| (bounds, thumb))
    }

    fn benchmark_track(
        &self,
        id: Option<&str>,
        cx: &App,
    ) -> Option<(&ParameterRowModel, Bounds<Pixels>, Point<Pixels>)> {
        let viewport = self.scroll.0.borrow().base_handle.bounds();
        self.visible_rows.iter().find_map(|entry| {
            let ListRow::Parameter { index, .. } = entry else {
                return None;
            };
            let row = &self.rows[*index];
            if id.is_some_and(|id| id != row.parameter.id) {
                return None;
            }
            let bounds = row.controls.as_ref()?.slider.read(cx).bounds();
            // Virtualized rows may retain nonzero bounds from measurement or
            // earlier paints, even when their track is outside the viewport.
            (row.parameter.minimum < row.parameter.maximum
                && bounds.size.width > px(0.)
                && viewport.contains(&bounds.center()))
            .then(|| {
                let fraction = ((row.parameter.value - row.parameter.minimum)
                    / (row.parameter.maximum - row.parameter.minimum))
                    .clamp(0., 1.);
                (
                    row,
                    bounds,
                    point(
                        bounds.left() + bounds.size.width * fraction,
                        bounds.center().y,
                    ),
                )
            })
        })
    }

    pub(crate) fn benchmark_slider_parameter(
        &self,
        cx: &App,
    ) -> Option<zipzi_editor_core::ParameterValue> {
        self.benchmark_track(crate::benchmark::parameter_overlay::track_parameter(), cx)
            .map(|(row, _, _)| row.parameter.clone())
    }
}

impl ParametersPanel {
    #[cfg(test)]
    pub(crate) fn row_input_in_test(&self, id: &str) -> Entity<InputState> {
        self.rows
            .iter()
            .find(|row| row.parameter.id == id)
            .and_then(|row| row.controls.as_ref())
            .expect("expected a visible parameter input")
            .input
            .clone()
    }

    #[cfg(test)]
    pub(crate) fn sorting_scroll_handle(&self) -> UniformListScrollHandle {
        self.scroll.clone()
    }

    #[cfg(test)]
    pub(crate) fn sorting_plans_built(&self, cx: &App) -> usize {
        self.sorting.read(cx).plans_built
    }

    fn toolbar(
        &self,
        motion: bool,
        interaction_reason: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PanelToolbar {
        let create_disabled = interaction_reason.is_some();
        let keyforms = if let Some(reason) = &interaction_reason {
            KeyformToolbarState::unavailable(reason.clone())
        } else {
            self.keyform_toolbar_state(cx)
        };
        let add_current = keyform_toolbar_button(
            "parameter-add-keyform",
            t!("parameter.add_keyform").into_owned(),
            KeyformGlyph::AddCurrent,
            zipzi_editor_core::ParameterKeyformAction::AddCurrent,
            keyforms.context.clone(),
            keyforms.add_current_reason,
            interaction_reason.clone(),
            cx,
        );
        let delete_current = keyform_toolbar_button(
            "parameter-delete-keyform",
            t!("parameter.delete_keyform").into_owned(),
            KeyformGlyph::DeleteCurrent,
            zipzi_editor_core::ParameterKeyformAction::DeleteCurrent,
            keyforms.context.clone(),
            keyforms.delete_current_reason,
            interaction_reason.clone(),
            cx,
        );
        let add_endpoints = keyform_toolbar_button(
            "parameter-add-two-keyforms",
            t!("parameter.add_endpoint_keyforms").into_owned(),
            KeyformGlyph::AddEndpoints,
            zipzi_editor_core::ParameterKeyformAction::AddEndpoints,
            keyforms.context.clone(),
            keyforms.add_endpoints_reason,
            interaction_reason.clone(),
            cx,
        );
        let add_three = keyform_toolbar_button(
            "parameter-add-three-keyforms",
            t!("parameter.add_endpoint_midpoint_keyforms").into_owned(),
            KeyformGlyph::AddThree,
            zipzi_editor_core::ParameterKeyformAction::AddEndpointsAndMidpoint,
            keyforms.context.clone(),
            keyforms.add_three_reason,
            interaction_reason.clone(),
            cx,
        );
        let delete_all = keyform_toolbar_button(
            "parameter-delete-all-keyforms",
            t!("parameter.delete_all_keyforms").into_owned(),
            KeyformGlyph::DeleteAll,
            zipzi_editor_core::ParameterKeyformAction::DeleteAll,
            keyforms.context,
            keyforms.delete_all_reason,
            interaction_reason.clone(),
            cx,
        );
        let add_keyforms = crate::ui::compact::group(
            "parameter-add-keyform-actions",
            t!("parameter.add_keyform_actions"),
            Axis::Horizontal,
            vec![add_current, add_endpoints, add_three],
        )
        .flex_shrink_0();
        let delete_keyforms = crate::ui::compact::group(
            "parameter-delete-keyform-actions",
            t!("parameter.delete_keyform_actions"),
            Axis::Horizontal,
            vec![delete_current, delete_all],
        )
        .flex_shrink_0();
        let link_button = self.link_toolbar_button(interaction_reason, cx);
        PanelToolbar::new("parameters-panel-toolbar")
            .control(management::creation_button(
                cx.weak_entity(),
                self.document_id,
                create_disabled,
            ))
            .control(self.expansion_button(window, cx))
            .control(self.related_filter_button(window, cx))
            .control(add_keyforms)
            .control(delete_keyforms)
            .control(link_button)
            .control(
                crate::ui::compact::header_button(Button::new("parameters-reset-defaults"))
                    .icon(IconName::RotateCcw)
                    .accessibility_label(t!("parameter.reset_defaults"))
                    .tooltip(if self.animation {
                        t!("parameter.model_tools_only")
                    } else {
                        t!("parameter.reset_defaults")
                    })
                    .disabled(
                        create_disabled
                            || self.rows.is_empty()
                            || !self.slider_interaction_allowed(window, cx),
                    )
                    .on_click(cx.listener({
                        let document = self.document_id;
                        move |this, _, window, cx| {
                            if let Some(document) = document {
                                this.reset_defaults(document, window, cx);
                            }
                        }
                    })),
            )
            .trailing_control(legend::LegendButton { motion })
    }

    fn keyform_toolbar_state(&self, cx: &App) -> KeyformToolbarState {
        let Some(document_id) = self.document_id else {
            return KeyformToolbarState::unavailable(
                t!("parameter.keyform_select_parameter").into_owned(),
            );
        };
        let Some(parameter_id) = self.navigation.inspected.as_ref().and_then(|object| {
            (object.kind == zipzi_editor_core::ObjectKind::Parameter).then(|| object.id.clone())
        }) else {
            return KeyformToolbarState::unavailable(
                t!("parameter.keyform_select_parameter").into_owned(),
            );
        };
        if !self.rows.iter().any(|row| row.parameter.id == parameter_id) {
            return KeyformToolbarState::unavailable(
                t!("parameter.keyform_select_parameter").into_owned(),
            );
        };
        let Some(owner) = self.owner.upgrade() else {
            return KeyformToolbarState::unavailable(
                t!("parameter.keyform_unavailable").into_owned(),
            );
        };
        let state = owner.read(cx);
        let Some(document) = state.editor.document() else {
            return KeyformToolbarState::unavailable(
                t!("parameter.keyform_unavailable").into_owned(),
            );
        };
        if !state.editor.parameter_keyforms_editable() {
            return KeyformToolbarState::unavailable(t!("parameter.shape_edit_only").into_owned());
        }
        if document
            .ensure_editable(state.editor.workspace_selection())
            .is_err()
        {
            return KeyformToolbarState::unavailable(t!("editor.object_locked").into_owned());
        }
        use zipzi_editor_core::ParameterKeyformAvailability::*;
        let availability = document.parameter_keyform_availability(&parameter_id);
        let context = Some((document_id, parameter_id));
        if let Actions {
            add_current,
            delete_current,
            requires_review,
            add_endpoints,
            add_three,
            delete_all,
        } = availability
        {
            return KeyformToolbarState {
                context,
                add_current_reason: (!add_current)
                    .then(|| t!("parameter.keyform_add_exists").into_owned()),
                delete_current_reason: (!delete_current).then(|| {
                    if requires_review {
                        t!("parameter.keyform_review").into_owned()
                    } else {
                        t!("parameter.keyform_delete_missing").into_owned()
                    }
                }),
                add_endpoints_reason: (!add_endpoints)
                    .then(|| t!("parameter.keyform_preset_exists").into_owned()),
                add_three_reason: (!add_three)
                    .then(|| t!("parameter.keyform_preset_exists").into_owned()),
                delete_all_reason: (!delete_all).then(|| {
                    if requires_review {
                        t!("parameter.keyform_review").into_owned()
                    } else {
                        t!("parameter.keyform_delete_all_missing").into_owned()
                    }
                }),
            };
        }
        let mut unavailable = KeyformToolbarState::unavailable(
            match availability {
                Unavailable => t!("parameter.keyform_unavailable"),
                SelectParameter => t!("parameter.keyform_select_parameter"),
                NormalOnly => t!("parameter.keyform_normal_only"),
                SelectTarget => t!("parameter.keyform_select_target"),
                Actions { .. } => unreachable!(),
            }
            .into_owned(),
        );
        unavailable.context = context;
        unavailable
    }

    fn link_toolbar_button(
        &self,
        interaction_reason: Option<String>,
        cx: &mut Context<Self>,
    ) -> Button {
        let state = if self.animation {
            LinkToolbarState::unavailable(t!("parameter.model_tools_only").into_owned())
        } else {
            self.link_toolbar_state(cx)
        };
        let label = t!(if state.linked {
            "parameter.unlink_parameters"
        } else {
            "parameter.link_parameters"
        })
        .into_owned();
        let disabled = interaction_reason.is_some() || state.reason.is_some();
        let tip = interaction_reason
            .or(state.reason)
            .unwrap_or_else(|| label.clone());
        let context = state.context;
        crate::ui::compact::header_button(crate::ui::compact::toggle(
            Button::new("parameter-toggle-link"),
            state.linked,
        ))
        .icon(IconName::Link)
        .accessibility_label(label)
        .tooltip(tip)
        .disabled(disabled)
        .on_click(cx.listener(move |this, _, window, cx| {
            if let Some((document, parameter)) = &context {
                this.toggle_parameter_link(*document, parameter, window, cx);
            }
        }))
    }

    fn link_toolbar_state(&self, cx: &App) -> LinkToolbarState {
        let Some(document_id) = self.document_id else {
            return LinkToolbarState::unavailable(
                t!("parameter.link_select_parameter").into_owned(),
            );
        };
        let Some(parameter_id) = self.navigation.inspected.as_ref().and_then(|object| {
            (object.kind == zipzi_editor_core::ObjectKind::Parameter).then(|| object.id.clone())
        }) else {
            return LinkToolbarState::unavailable(
                t!("parameter.link_select_parameter").into_owned(),
            );
        };
        let Some(owner) = self.owner.upgrade() else {
            return LinkToolbarState::unavailable(t!("parameter.keyform_unavailable").into_owned());
        };
        let state = owner.read(cx);
        let Some(document) = state.editor.document() else {
            return LinkToolbarState::unavailable(t!("parameter.keyform_unavailable").into_owned());
        };
        if !self.rows.iter().any(|row| row.parameter.id == parameter_id) {
            return LinkToolbarState::unavailable(
                t!("parameter.link_select_parameter").into_owned(),
            );
        }
        let context = Some((document_id, parameter_id.clone()));
        if document.parameter_link_partner(&parameter_id).is_some() {
            return LinkToolbarState {
                context,
                linked: true,
                reason: None,
            };
        }
        let Some(next_id) = document.adjacent_next_parameter(&parameter_id) else {
            return LinkToolbarState {
                context,
                linked: false,
                reason: Some(t!("parameter.link_no_adjacent_next").into_owned()),
            };
        };
        if document.parameter_link_partner(&next_id).is_some() {
            return LinkToolbarState {
                context,
                linked: false,
                reason: Some(t!("parameter.link_next_already_linked").into_owned()),
            };
        }
        LinkToolbarState {
            context,
            linked: false,
            reason: None,
        }
    }

    fn refresh_visible_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_parameter_drag(window, cx);
        let related = self.only_related.then(|| {
            self.rows
                .iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    (row.directly_related || row.indirectly_related).then_some(index)
                })
                .collect()
        });
        self.visible_rows =
            grouping::visible_rows(&self.layout, &self.collapsed_groups, related.as_ref()).into();
        self.reconcile_navigation(cx);
        for row in self.visible_rows.iter() {
            if let ListRow::Parameter { index, depth } = row {
                let row = &mut self.rows[*index];
                if row.depth != *depth {
                    row.depth = *depth;
                    if let Some(controls) = &row.controls {
                        controls.view.update(cx, |view, cx| {
                            view.depth = *depth;
                            cx.notify();
                        });
                    }
                }
            }
        }
        self.rebuild_linked_rows();
        self.refresh_linked_rows(cx);
    }

    fn rebuild_linked_rows(&mut self) {
        self.linked_rows.clear();
        let links: HashSet<_> = self
            .links
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        for pair in self.visible_rows.windows(2) {
            let [
                ListRow::Parameter { index: top, .. },
                ListRow::Parameter { index: bottom, .. },
            ] = pair
            else {
                continue;
            };
            let a = &self.rows[*top].parameter;
            let b = &self.rows[*bottom].parameter;
            if a.group_id == b.group_id
                && links.contains(&(a.id.as_str(), b.id.as_str()))
                && !self.linked_rows.contains_key(top)
            {
                self.linked_rows.insert(*top, (*top, *bottom));
                self.linked_rows.insert(*bottom, (*top, *bottom));
            }
        }
    }

    fn refresh_linked_rows(&mut self, cx: &mut Context<Self>) {
        use view::{LinkedPadState, LinkedRole};
        for &index in &self.active_rows {
            let row = &self.rows[index];
            let Some(controls) = &row.controls else {
                continue;
            };
            let next_linked = self.linked_rows.get(&index).and_then(|&(top, bottom)| {
                let top_row = &self.rows[top];
                let bottom_row = &self.rows[bottom];
                Some(LinkedPadState {
                    role: if index == top {
                        LinkedRole::Top
                    } else {
                        LinkedRole::Bottom
                    },
                    top_parameter: top_row.parameter.clone(),
                    bottom_parameter: bottom_row.parameter.clone(),
                    points: top_row.visual.joint_keys(&bottom_row.visual).into(),
                    top_visual: top_row.visual.clone(),
                    bottom_visual: bottom_row.visual.clone(),
                    top_slider: top_row.controls.as_ref()?.slider.clone(),
                    bottom_slider: bottom_row.controls.as_ref()?.slider.clone(),
                })
            });
            if controls.view.read(cx).linked == next_linked {
                continue;
            }
            controls.view.update(cx, |view, cx| {
                let partner = |link: &LinkedPadState| match link.role {
                    LinkedRole::Top => link.bottom_slider.clone(),
                    LinkedRole::Bottom => link.top_slider.clone(),
                };
                if view.linked.as_ref().map(partner) != next_linked.as_ref().map(partner) {
                    view._partner_observe = next_linked
                        .as_ref()
                        .map(|link| cx.observe(&partner(link), |_, _, cx| cx.notify()));
                }
                view.linked = next_linked;
                cx.notify();
            });
        }
    }
}

impl EventEmitter<PanelEvent> for ParametersPanel {}
impl Focusable for ParametersPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl BasePanel for ParametersPanel {
    fn panel_name(&self) -> &'static str {
        "Parameters"
    }
    fn zoomable(&self, _: &App) -> bool {
        false
    }
}
impl Panel for ParametersPanel {
    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t!("editor.parameters")
    }
}

impl crate::docking::header::PanelHeader for ParametersPanel {
    fn header_min_width(&self) -> Pixels {
        // Eleven buttons and the gaps between their groups.
        px(236.)
    }

    fn render_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let dialog = window.has_active_dialog(cx);
        let (interaction_reason, motion) = self.owner.upgrade().map_or(
            (
                Some(t!("parameter.keyform_unavailable").into_owned()),
                false,
            ),
            |owner| {
                let state = owner.read(cx);
                let target = state.editor.edit_target();
                let blocked = state.modal
                    || dialog
                    || state.editor.is_busy()
                    || state.authoring.mesh_generation.is_some();
                let modeling = matches!(
                    target,
                    zipzi_editor_core::EditTarget::Setup | zipzi_editor_core::EditTarget::Character
                );
                let reason = if blocked {
                    Some(t!("parameter.keyform_finish_operation").into_owned())
                } else if !modeling {
                    Some(t!("parameter.model_tools_only").into_owned())
                } else {
                    None
                };
                (reason, target == zipzi_editor_core::EditTarget::Motion)
            },
        );
        self.toolbar(motion, interaction_reason, window, cx)
            .into_any_element()
    }
}

impl Render for ParametersPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = crate::benchmark::parameter_overlay::ui_span("ui.parameters_render");
        let disabled = self.rows_disabled;
        let row_count = self.visible_rows.len();
        let panel = cx.entity();
        let document = self.owner.upgrade().and_then(|owner| {
            owner
                .read(cx)
                .editor
                .document()
                .map(zipzi_editor_core::Document::skeletal_document)
        });
        let default_color = crate::theme::ObjectColorKind::ParameterGroup.preference(cx);
        let rows = self.visible_rows.clone();
        let theme = cx.theme().clone();

        sorting::panel_actions(div().id("parameters-panel"), &self.sorting)
            .test_support()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .key_context("ZipziPalette")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::parameter_key_down))
            .child(
                canvas(|_, _, _| (), {
                    let panel = panel.downgrade();
                    move |_, _, window, _| {
                        window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture
                                && crate::benchmark::ignore_native_pointer_event()
                            {
                                cx.stop_propagation();
                            }
                        });
                        let moving = panel.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture
                                && moving
                                    .update(cx, |panel, cx| {
                                        panel.move_slider_drag(event, window, cx)
                                    })
                                    .unwrap_or(false)
                            {
                                cx.stop_propagation();
                            }
                        });
                        let releasing = panel.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture
                                && crate::benchmark::ignore_native_pointer_event()
                            {
                                cx.stop_propagation();
                                return;
                            }
                            if phase == DispatchPhase::Capture
                                && event.button == MouseButton::Left
                                && releasing
                                    .update(cx, |panel, cx| {
                                        panel.release_parameter_drag(event.position, window, cx)
                                    })
                                    .unwrap_or(false)
                            {
                                cx.stop_propagation();
                            }
                        });
                    }
                })
                .absolute()
                .size_full(),
            )
            .child(if row_count == 0 {
                div()
                    .p_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t!(if self.only_related {
                        "parameter.no_related"
                    } else {
                        "editor.no_parameters"
                    }))
                    .into_any_element()
            } else {
                // A drag repaints this panel; keep work proportional to visible rows.
                sorting::scroll_area(
                    uniform_list("parameters-scroll-area", row_count, move |range, _, cx| {
                        let state = panel.read(cx);
                        let weak = panel.downgrade();
                        let height = crate::ui::compact::scaled(PARAMETER_ROW_HEIGHT, cx);
                        range
                            .map(|index| match &rows[index] {
                                ListRow::Parameter { index, .. } => {
                                    let row = &state.rows[*index];
                                    if let Some(controls) = &row.controls {
                                        controls
                                            .view
                                            .clone()
                                            .cached(StyleRefinement::default().w_full().h(height))
                                            .into_any_element()
                                    } else {
                                        div()
                                            .h(height)
                                            .w_full()
                                            .child(row.parameter.name.clone())
                                            .into_any_element()
                                    }
                                }
                                ListRow::Group {
                                    id, name, depth, ..
                                } => {
                                    let color = id.as_deref().and_then(|id| {
                                        document
                                            .as_ref()
                                            .and_then(|doc| {
                                                doc.editor_state().get(id).display_color
                                            })
                                            .or(default_color)
                                    });
                                    state
                                        .group_header(
                                            id.clone(),
                                            name.clone(),
                                            *depth,
                                            color,
                                            disabled,
                                            weak.clone(),
                                        )
                                        .into_any_element()
                                }
                            })
                            .collect()
                    }),
                    &self.sorting,
                    &self.scroll,
                    row_count,
                )
                .flex_1()
                .min_h_0()
                .track_scroll(&self.scroll)
                .map(|list| {
                    crate::ui::compact::scroll_frame(list, &self.scroll)
                        .id("parameters-scroll-frame")
                        .test_support()
                })
                .into_any_element()
            })
            .when(self.document_id.is_some(), |panel| {
                panel.child(sorting::root_drop_target(
                    "parameters-root-drop",
                    &self.sorting,
                    SortItem::Group(None),
                    cx,
                ))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::format_one_decimal;

    #[test]
    fn parameter_display_truncates_to_one_decimal_without_rounding() {
        for (value, expected) in [
            (0., "0.0"),
            (-0., "0.0"),
            (30., "30.0"),
            (-30., "-30.0"),
            (0.375, "0.3"),
            (0.7, "0.7"),
            (1.59, "1.5"),
            (-1.59, "-1.5"),
            (0.099, "0.0"),
            (-0.099, "0.0"),
            (f32::MAX, "340282350000000000000000000000000000000.0"),
        ] {
            assert_eq!(
                format_one_decimal(f64::from(value)),
                expected,
                "value = {value}"
            );
        }
    }
}
