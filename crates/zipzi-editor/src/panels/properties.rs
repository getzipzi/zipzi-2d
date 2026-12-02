mod animation;
mod binding;
mod business;
mod controls;
mod cursor_mapping;
mod deformer;
mod deformer_original;
mod glue;
mod observe;
pub(crate) mod physics;
mod rich_controls;
mod rows;
mod selection;
mod slot_skin;
mod table;
mod texture;
use crate::properties;
use crate::ui::property_details as details;
use rows::{Row, RowProjectionKey};

use crate::properties::{PropertyTarget, form::PropertyForm};
use crate::{EditorView, t, ui::compact};
use controls::FieldControl;
use gpui_kit::component::{
    ActiveTheme, Disableable, Selectable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dock::{BasePanel, Panel, PanelEvent},
    scroll::ScrollableElement,
};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;
use zipzi_editor_core::{DocumentId, ObjectRef, PropertyKey};

pub struct PropertiesPanel {
    physics: physics::PhysicsState,
    cursor_mapping: Option<cursor_mapping::CursorMappingPicker>,
    pub(crate) timeline_id: zipzi_editor_core::TimelineId,
    target: Option<PropertyTarget>,
    locked_target: Option<(zipzi_editor_core::InspectionContextToken, PropertyTarget)>,
    form: PropertyForm,
    definition: properties::FormDefinition,
    details: properties::Details,
    readonly_key: Option<(DocumentId, ObjectRef, u64, String)>,
    readonly_rows: Arc<[Row]>,
    readonly_builds: u64,
    controls: std::collections::HashMap<PropertyKey, FieldControl>,
    selects: std::collections::HashMap<PropertyKey, controls::SelectControl>,
    slot_color: Option<slot_skin::SlotColorControl>,
    colors: std::collections::HashMap<PropertyKey, rich_controls::ColorControl>,
    preview: Option<(PropertyKey, properties::PreviewToken)>,
    epoch: u64,
    context: Option<zipzi_editor_core::EditingContextToken>,
    snapshot: Option<PropertySnapshot>,
    disabled: bool,
    visible: bool,
    scroll: ListState,
    scroll_key: Option<PropertyTarget>,
    rows: Arc<[Row]>,
    rows_key: Option<RowProjectionKey>,
    fold_revision: u64,
    #[cfg(test)]
    projection_builds: usize,
    #[cfg(test)]
    choice_builds: usize,
    #[cfg(test)]
    renders: usize,
    #[cfg(test)]
    row_builds: usize,
    collapsed: std::collections::HashSet<String>,
    owner: WeakEntity<EditorView>,
    focus: FocusHandle,
    observed: Option<observe::ObservedState>,
    _observe: Subscription,
}

#[derive(PartialEq, Eq)]
struct PropertySnapshot {
    target: PropertyTarget,
    model_generation: u64,
    sample_time: Option<u32>,
    modeling_pose: Option<u64>,
    animation_pose: Option<zipzi_editor_core::TimelineCandidateIdentity>,
}

impl PropertiesPanel {
    pub(crate) fn input_region(
        panel: &Entity<Self>,
        cx: &App,
    ) -> crate::input_routing::InputRegion {
        use crate::input_routing::{InputRegion, InputTarget, LocalTarget};
        let panel = panel.read(cx);
        let timeline = panel.timeline_id;
        InputRegion::new(panel.focus.clone(), move |editor, _| {
            Some(InputTarget::new(
                editor
                    .timeline_binding(timeline)
                    .map(LocalTarget::Timeline)
                    .unwrap_or(LocalTarget::Panel(zipzi_editor_core::PanelKind::Properties)),
            ))
        })
    }

    pub fn new(owner: WeakEntity<EditorView>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            cx.on_release(|this: &mut Self, cx| {
                let panel = this.timeline_id;
                let owner = this.owner.clone();
                let preview = this.preview.take();
                let target = this.target.clone();
                cx.defer(move |cx| {
                    if let Some((id, token)) = preview {
                        let _ = owner.update(cx, |state, cx| {
                            state.editor.unregister_timeline(panel);
                            token.cancel(&mut state.editor);
                            if let Some(target) = target {
                                if let Some(form) = state.property_forms.entries.get_mut(&target) {
                                    form.reload_field(id);
                                }
                            }
                            state.redraw(cx);
                        });
                    }
                });
            })
            .detach();
            Self {
                physics: physics::PhysicsState::new(),
                cursor_mapping: None,
                timeline_id: zipzi_editor_core::TimelineId::new(),
                target: None,
                locked_target: None,
                form: PropertyForm::default(),
                definition: Default::default(),
                details: Default::default(),
                readonly_key: None,
                readonly_rows: Arc::from([]),
                readonly_builds: 0,
                controls: Default::default(),
                selects: Default::default(),
                slot_color: None,
                colors: Default::default(),
                preview: None,
                epoch: 0,
                context: None,
                snapshot: None,
                disabled: true,
                visible: false,
                scroll: ListState::new(0, ListAlignment::Top, px(24.))
                    .with_uniform_item_height(px(24.)),
                scroll_key: None,
                rows: Arc::from([]),
                rows_key: None,
                fold_revision: 0,
                #[cfg(test)]
                projection_builds: 0,
                #[cfg(test)]
                choice_builds: 0,
                #[cfg(test)]
                renders: 0,
                #[cfg(test)]
                row_builds: 0,
                collapsed: [
                    "$details".into(),
                    slot_skin::OTHER_PLACEHOLDERS.into(),
                    "deformer-original".into(),
                    "deformer-bezier".into(),
                    properties::bone::TRANSFORM_SECTION.into(),
                    properties::bone::DISPLAY_SECTION.into(),
                    "physics-normalization".into(),
                    "physics-global".into(),
                    "skeletal.advanced".into(),
                ]
                .into(),
                focus: cx.focus_handle(),
                observed: None,
                _observe: cx.observe_in(
                    &owner.upgrade().unwrap(),
                    window,
                    |this, _, window, cx| {
                        this.observe_owner(window, cx);
                    },
                ),
                owner,
            }
        })
    }
}

impl EventEmitter<PanelEvent> for PropertiesPanel {}
impl Focusable for PropertiesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl BasePanel for PropertiesPanel {
    fn panel_name(&self) -> &'static str {
        "Properties"
    }
    fn zoomable(&self, _: &App) -> bool {
        false
    }
}
impl Panel for PropertiesPanel {
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t!("editor.properties")
    }
}

impl crate::docking::header::PanelHeader for PropertiesPanel {
    fn header_min_width(&self) -> Pixels {
        px(compact::HEADER_CONTROL)
    }

    fn render_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let button = self
            .inspection_lock_button(cx)
            .disabled(self.inspection_lock_disabled(window, cx));
        super::toolbar::PanelToolbar::new("properties-panel-toolbar")
            .action(move |_| button)
            .into_any_element()
    }
}

impl PropertiesPanel {
    pub(crate) fn header_state(
        panel: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> (bool, bool, String) {
        panel.update(cx, |panel, cx| {
            (
                panel.locked_target.is_some(),
                panel.inspection_lock_disabled(window, cx),
                rust_i18n::locale().to_string(),
            )
        })
    }

    fn resolved_target(&self, editor: &zipzi_editor_core::Editor) -> Option<PropertyTarget> {
        if let Some((context, target)) = &self.locked_target {
            if editor.inspection_context_token() == Some(*context)
                && editor
                    .document()
                    .is_some_and(|doc| doc.object_index().get(&target.object).is_some())
            {
                let mut target = target.clone();
                target.scope = if target.timeline.is_none()
                    && matches!(
                        target.object.kind,
                        zipzi_editor_core::ObjectKind::Motion
                            | zipzi_editor_core::ObjectKind::Expression
                    ) {
                    zipzi_editor_core::PropertyScope::Resource {
                        revision: editor.document()?.model_generation(),
                    }
                } else {
                    editor.document()?.property_scope(&target.object)
                };
                return Some(target);
            }
        }
        properties::target(editor)
    }

    fn summary(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let state = owner.read(cx);
        let Some(target) = &self.target else {
            return Empty.into_any_element();
        };
        let Some((name, kind, locked)) = target.title(&state.editor) else {
            return Empty.into_any_element();
        };
        crate::ui::object_identity::render_title("property", name, kind, locked, cx)
    }

    fn inspection_lock_button(&self, cx: &mut Context<Self>) -> Button {
        let pinned = self.locked_target.is_some();
        let label = if pinned {
            t!("editor.unlock_inspection")
        } else {
            t!("editor.lock_inspection")
        };
        Button::new("property-inspection-lock")
            .icon(if pinned {
                gpui_kit::assets::IconName::Lock
            } else {
                gpui_kit::assets::IconName::LockOpen
            })
            .selected(pinned)
            .toggled(pinned)
            .accessibility_label(label.clone())
            .tooltip(label)
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_inspection_lock(window, cx);
            }))
    }

    fn inspection_lock_disabled(&self, window: &mut Window, cx: &mut App) -> bool {
        !self.visible
            || self.owner.upgrade().is_none_or(|owner| {
                let state = owner.read(cx);
                state.modal || state.editor.is_busy() || state.editor.exiting()
            })
            || window.has_active_dialog(cx)
            || self
                .target
                .as_ref()
                .is_none_or(|target| !target.has_object_details())
    }

    fn toggle_inspection_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_form(window, cx);
        if self.inspection_lock_disabled(window, cx) {
            return;
        }
        self.finish_text_preview(cx);
        if self.locked_target.is_some() {
            self.locked_target = None;
        } else if let (Some(context), Some(target)) = (
            self.owner
                .upgrade()
                .and_then(|owner| owner.read(cx).editor.inspection_context_token()),
            self.target.clone(),
        ) {
            self.locked_target = Some((context, target));
        }
        self.sync_form(window, cx);
        self.remember_observed(cx);
        cx.notify();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn properties_cache_stats(&self) -> (u64, usize) {
        (self.readonly_builds + self.details.builds, self.rows.len())
    }

    #[cfg(test)]
    pub(crate) fn work_counts(&self) -> (usize, usize, usize) {
        (self.projection_builds, self.choice_builds, self.renders)
    }

    #[allow(dead_code)]
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn last_row_id(&self) -> Option<ElementId> {
        match self.rows.last()? {
            Row::TextureAction {
                object, control, ..
            } => {
                Some(SharedString::from(format!("texture-{}-{}", control.key(), object.id)).into())
            }
            Row::BindingAction {
                object, control, ..
            } => {
                Some(SharedString::from(format!("binding-{}-{}", control.key(), object.id)).into())
            }
            Row::BindingNavigate { object, .. } => {
                Some(SharedString::from(format!("binding-inspect-{}", object.id)).into())
            }
            Row::Navigation => Some("property-navigation".into()),
            Row::Rig(row) => Some(row.id().into()),
            Row::WarpGrid => Some("property-input-columns".into()),
            Row::WarpBezierGrid => Some("property-input-bezier_columns".into()),
            Row::WarpShapeActions => Some("property-warp-shape".into()),
            Row::DeformerOriginal => Some("property-deformer-original".into()),
            Row::BusinessActions(object) => {
                Some(SharedString::from(format!("business-action-new-{}", object.id)).into())
            }
            Row::AnimationActions(object) => {
                Some(SharedString::from(format!("expression-action-new-{}", object.id)).into())
            }
            Row::GlueActions(_) => Some("glue-paint-weights".into()),
            Row::GlueFollow(_) => Some("property-glue-follow".into()),
            Row::Value { field, .. } => {
                Some(SharedString::from(format!("object-property-{field}")).into())
            }
            Row::Detail(row) => row.id(),
            Row::Field(id) => {
                Some(SharedString::from(format!("object-property-{}", id.identity())).into())
            }
            Row::Group { key, .. } => {
                Some(SharedString::from(format!("property-group-{key}")).into())
            }
            Row::Array { key, .. } => {
                Some(SharedString::from(format!("property-array-{key}")).into())
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn row_builds(&self) -> usize {
        self.row_builds
    }

    #[cfg(test)]
    pub(crate) fn field_input(
        &self,
        id: PropertyKey,
    ) -> Entity<gpui_kit::component::input::InputState> {
        self.controls[&id].input.clone()
    }

    fn property_group(
        &self,
        key: String,
        label: String,
        collapsed: bool,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(SharedString::from(format!("property-group-{key}")))
            .ghost()
            .xsmall()
            .h(compact::rem(compact::ROW))
            .w_full()
            .justify_start()
            .accessibility_label(label.clone())
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(compact::rem(6.))
                    .child(
                        gpui_kit::component::Icon::new(if collapsed {
                            gpui_kit::assets::IconName::ChevronRight
                        } else {
                            gpui_kit::assets::IconName::ChevronDown
                        })
                        .xsmall(),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .child(label),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.collapsed.remove(&key) {
                    this.collapsed.insert(key.clone());
                }
                this.fold_revision += 1;
                cx.notify();
            }))
    }

    fn render_row(&mut self, row: &Row, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(test)]
        {
            self.row_builds += 1;
        }
        let content = match row {
            Row::TextureAction {
                object,
                control,
                label,
            } => self.texture_action(object, *control, label, cx),
            Row::BindingAction {
                object,
                control,
                label,
            } => self.binding_action(object, *control, label, cx),
            Row::BindingNavigate { object, label } => self.binding_action(
                object,
                crate::authoring::binding::Control::Inspect,
                label,
                cx,
            ),
            Row::Navigation => self.render_navigation(cx),
            Row::Rig(row) => self.slot_skin_row(row, window, cx),
            Row::WarpGrid => self.warp_density_fields(false, window, cx),
            Row::WarpBezierGrid => self.warp_density_fields(true, window, cx),
            Row::WarpShapeActions => self.warp_shape_actions(cx),
            Row::DeformerOriginal => self.deformer_original_actions(cx),
            Row::AnimationActions(object) => self.animation_actions(object, cx),
            Row::BusinessActions(object) => self.business_actions(object, cx),
            Row::GlueActions(object) => self.glue_actions(object, cx),
            Row::GlueFollow(object) => self.glue_follow(object, cx),
            Row::Field(id) if id.object_kind() == zipzi_editor_core::ObjectKind::Slot => {
                self.render_inline_field(*id, window, cx)
            }
            Row::Field(id) => self.render_field(*id, window, cx),
            Row::Detail(row) => details::render(row, cx),
            Row::Group {
                key,
                label,
                collapsed,
            } => div()
                .id(SharedString::from(format!("property-group-state-{key}")))
                .test_support()
                .aria_expanded(!collapsed)
                .child(self.property_group(key.clone(), label.clone(), *collapsed, cx))
                .into_any_element(),
            Row::Array {
                key,
                label,
                count,
                collapsed,
            } => {
                let label = label.clone();
                let collapse_key = format!("$array:{key}");
                let count = *count;
                Button::new(SharedString::from(format!("property-array-{key}")))
                    .ghost()
                    .xsmall()
                    .h(compact::rem(compact::ROW))
                    .w_full()
                    .justify_start()
                    .accessibility_label(label.clone())
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(compact::rem(compact::PADDING))
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(compact::rem(4.))
                                    .child(
                                        gpui_kit::component::Icon::new(if *collapsed {
                                            gpui_kit::assets::IconName::ChevronRight
                                        } else {
                                            gpui_kit::assets::IconName::ChevronDown
                                        })
                                        .xsmall(),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(cx.theme().muted_foreground)
                                            .child(label),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(compact::rem(5.))
                                    .rounded(compact::rem(compact::RADIUS))
                                    .bg(cx.theme().muted)
                                    .text_size(compact::rem(compact::CAPTION))
                                    .text_color(cx.theme().muted_foreground)
                                    .font_family(".AppleSystemUIFontMonospaced")
                                    .child(count.to_string()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.collapsed.remove(&collapse_key) {
                            this.collapsed.insert(collapse_key.clone());
                        }
                        this.fold_revision += 1;
                        cx.notify();
                    }))
                    .into_any_element()
            }
            Row::Value {
                field,
                array_key,
                label,
                item_index,
                value,
            } => {
                let value_el = render_readonly_value(value, cx);
                if array_key.is_some() {
                    let tooltip = SharedString::from(match (item_index, label.is_empty()) {
                        (Some(idx), true) => format!("#{idx}"),
                        (Some(idx), false) => format!("#{idx} {label}"),
                        (None, _) => label.clone(),
                    });
                    div()
                        .id(SharedString::from(format!("object-property-{field}")))
                        .test_support()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .min_w_0()
                        .min_h(compact::rem(compact::ROW))
                        .gap(compact::rem(compact::GAP))
                        .text_size(compact::rem(compact::BODY))
                        .line_height(compact::rem(16.))
                        .ml(compact::rem(2.))
                        .pl(compact::rem(7.))
                        .border_l_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .id(SharedString::from(format!("property-label-{field}")))
                                .test_support()
                                .w(compact::rem(122.))
                                .min_w_0()
                                .py(compact::rem(3.))
                                .flex()
                                .items_center()
                                .gap(compact::rem(4.))
                                .text_color(cx.theme().muted_foreground)
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(tooltip.clone())
                                        .build(window, cx)
                                })
                                .child(
                                    div()
                                        .w(compact::rem(20.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .when_some(*item_index, |slot, idx| {
                                            slot.child(
                                                div()
                                                    .px(compact::rem(3.))
                                                    .rounded(compact::rem(2.))
                                                    .bg(cx.theme().muted)
                                                    .text_size(compact::rem(compact::CAPTION))
                                                    .line_height(compact::rem(14.))
                                                    .font_family(".AppleSystemUIFontMonospaced")
                                                    .child(format!("#{idx}")),
                                            )
                                        }),
                                )
                                .when(!label.is_empty(), |el| {
                                    el.child(div().min_w_0().truncate().child(label.clone()))
                                }),
                        )
                        .child(
                            div()
                                .flex_grow(1.)
                                .flex_basis(compact::rem(70.))
                                .min_w_0()
                                .min_h(compact::rem(compact::CONTROL))
                                .flex()
                                .items_center()
                                .child(value_el),
                        )
                        .into_any_element()
                } else {
                    compact::property_row(label.clone(), value_el, cx)
                        .id(SharedString::from(format!("object-property-{field}")))
                        .test_support()
                        .into_any_element()
                }
            }
        };
        div()
            .w_full()
            .px(compact::rem(compact::PADDING))
            .pb(compact::rem(compact::GAP))
            .child(content)
            .into_any_element()
    }
}

fn render_readonly_value(value: &str, cx: &App) -> AnyElement {
    if value.is_empty() || value == "[]" {
        return div()
            .id("property-value")
            .test_support()
            .w_full()
            .min_w_0()
            .flex()
            .justify_end()
            .child(
                div()
                    .px(compact::rem(4.))
                    .rounded(compact::rem(2.))
                    .bg(cx.theme().muted)
                    .text_size(compact::rem(compact::CAPTION))
                    .text_color(cx.theme().muted_foreground)
                    .child("—"),
            )
            .into_any_element();
    }
    if value.starts_with('[') && value.ends_with(']') {
        if let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(value) {
            if !items.is_empty() {
                let strings: Vec<String> = items
                    .iter()
                    .map(|item| match item {
                        serde_json::Value::String(s) => s.clone(),
                        _ => item.to_string(),
                    })
                    .collect();
                let tooltip = SharedString::from(strings.join(", "));
                let max_inline = 4;
                let shown = strings.len().min(max_inline);
                let extra = strings.len().saturating_sub(max_inline);
                let mut row = div()
                    .id("property-value")
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .items_center()
                    .gap(compact::rem(compact::GAP))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tooltip.clone())
                            .build(window, cx)
                    });
                for item in strings.into_iter().take(shown) {
                    let numeric = item.parse::<f64>().is_ok();
                    row = row.child(
                        div()
                            .max_w(compact::rem(84.))
                            .truncate()
                            .px(compact::rem(4.))
                            .rounded(compact::rem(2.))
                            .bg(cx.theme().muted)
                            .text_size(compact::rem(compact::CAPTION))
                            .when(numeric, |pill| {
                                pill.font_family(".AppleSystemUIFontMonospaced")
                            })
                            .child(item),
                    );
                }
                if extra > 0 {
                    row = row.child(
                        div()
                            .px(compact::rem(4.))
                            .rounded(compact::rem(2.))
                            .bg(cx.theme().muted)
                            .text_size(compact::rem(compact::CAPTION))
                            .text_color(cx.theme().muted_foreground)
                            .font_family(".AppleSystemUIFontMonospaced")
                            .child(format!("+{extra}")),
                    );
                }
                return row.into_any_element();
            }
        }
    }
    compact::property_value(value.to_owned()).into_any_element()
}

impl Render for PropertiesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = crate::benchmark::parameter_overlay::ui_span("ui.properties_render");
        #[cfg(test)]
        {
            self.renders += 1;
        }
        self.physics.visible = false;
        self.sync_form(window, cx);
        self.remember_observed(cx);
        let root = div()
            .id("properties-panel")
            .test_support()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                let finish = this.preview.as_ref().is_some_and(|(id, _)| {
                    this.field_spec(*id).live_text
                        && this.controls.get(id).is_some_and(|control| {
                            !control
                                .input
                                .read(cx)
                                .input_bounds()
                                .contains(&event.position)
                        })
                });
                if finish {
                    this.finish_text_preview(cx);
                }
            }))
            .on_action(
                cx.listener(|this, action: &crate::actions::RunCommand, window, cx| {
                    if !matches!(
                        action.id,
                        zipzi_editor_core::CommandId::CommitProperty
                            | zipzi_editor_core::CommandId::CancelProperty
                    ) {
                        cx.propagate();
                        return;
                    }
                    if action.invocation.is_some_and(|command| {
                        command.document() != this.target.as_ref().map(|target| target.document)
                    }) {
                        cx.stop_propagation();
                        return;
                    }
                    this.property_action(action.id, window, cx);
                    cx.stop_propagation();
                }),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.escape(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_xs();
        let Some(owner) = self.owner.upgrade() else {
            return root.into_any_element();
        };
        let state = owner.read(cx);
        let Some(doc) = state.editor.document() else {
            self.scroll_key = None;
            self.rows = Arc::from([]);
            self.rows_key = None;
            self.scroll.reset(0);
            return root
                .child(div().p_2().child(t!("editor.no_document")))
                .into_any_element();
        };
        let Some(document) = state.editor.active_id() else {
            return root.into_any_element();
        };
        if let Some(draft) = state.constraint_draft() {
            return root
                .child(crate::authoring::constraints::draft_form(
                    draft,
                    doc,
                    owner.downgrade(),
                ))
                .into_any_element();
        }
        let root = if let Some(target) = self
            .target
            .as_ref()
            .filter(|t| t.object.kind == zipzi_editor_core::ObjectKind::RigConstraint)
            && state.editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling)
            && let Some(context) = crate::authoring::AuthoringContext::capture(&state.editor)
        {
            let object = target.object.clone();
            let owner = owner.downgrade();
            let root = root.child(crate::authoring::constraints::management::skin_menu(
                owner.clone(),
                doc,
                context,
                &object.id,
            ));
            let mut root = root.child(crate::authoring::constraints::audition::buttons(
                owner.clone(),
                doc,
                context,
                &object.id,
                state.audition_active(),
            ));
            let model = doc.skeletal_document();
            if let Some(c) = model.skeletal_constraint(&object.id) {
                let path = matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Path { .. });
                if path && model.setup_path_member(&c.target).is_some() {
                    let w = owner.clone();
                    let object = object.clone();
                    root = root.child(
                        Button::new("constraint-edit-active-path")
                            .small()
                            .label(t!("skeletal.edit_path"))
                            .on_click(move |_, window, cx| {
                                _ = w.update(cx, |v, cx| {
                                    v.edit_path_shape(context, &object, window, cx)
                                });
                            }),
                    );
                }
                let mut links = div().flex().flex_wrap().gap_1();
                let bone = zipzi_editor_core::ObjectKind::Bone;
                for (i, reference) in c
                    .bones
                    .iter()
                    .map(|b| zipzi_editor_core::ObjectRef::new(bone, b))
                    .chain((!c.target.is_empty()).then(|| {
                        zipzi_editor_core::ObjectRef::new(
                            if path {
                                zipzi_editor_core::ObjectKind::Slot
                            } else {
                                bone
                            },
                            &c.target,
                        )
                    }))
                    .enumerate()
                {
                    let owner = owner.clone();
                    let label = doc.object_index().name(&reference).to_owned();
                    let label = if i == c.bones.len()
                        && matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Ik { .. })
                    {
                        format!("{} · {label}", t!("skeletal.operate_target"))
                    } else {
                        label
                    };
                    links = links.child(
                        Button::new(("constraint-reference", i))
                            .xsmall()
                            .label(label)
                            .on_click(move |_, win, cx| {
                                _ = owner.update(cx, |v, cx| {
                                    if crate::authoring::AuthoringContext::capture(&v.editor)
                                        == Some(context)
                                    {
                                        let result = v.inspect_authoring_object(
                                            document,
                                            reference.clone(),
                                            false,
                                            win,
                                            cx,
                                        );
                                        v.complete_edit(result, cx);
                                    }
                                });
                            }),
                    );
                }
                root = root.child(links);
            }
            root.child(
                Button::new("edit-constraint-references")
                    .small()
                    .label(t!("skeletal.edit_references"))
                    .on_click(move |_, window, cx| {
                        _ = owner.update(cx, |view, cx| {
                            view.edit_constraint_references(context, &object, window, cx)
                        });
                    }),
            )
        } else {
            root
        };
        let root = if let Some(projection) = state.editor.timeline_projection()
            && let Some(t) = self.target.as_ref().and_then(|t| t.timeline.as_ref())
            && let Some(id) = crate::properties::timeline::selected_constraint(t, &projection)
        {
            let owner = owner.downgrade();
            let frame = state.editor.animation().map_or(0., |a| a.edit_time) * projection.fps;
            let clip = doc
                .skeletal_document()
                .motion(&projection.clip_id)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            root.child(
                Button::new("timeline-locate-constraint")
                    .small()
                    .label(format!(
                        "{clip} · {} {:.0} · {}",
                        t!("timeline.frame"),
                        frame,
                        t!("skeletal.locate_modeling")
                    ))
                    .on_click(move |_, win, cx| {
                        _ = owner.update(cx, |v, cx| {
                            if v.editor.active_id() != Some(document) {
                                return;
                            }
                            v.switch_workspace(zipzi_editor_core::WorkspaceKind::Modeling, win, cx);
                            let result = v.inspect_authoring_object(
                                document,
                                zipzi_editor_core::ObjectRef::new(
                                    zipzi_editor_core::ObjectKind::RigConstraint,
                                    &id,
                                ),
                                false,
                                win,
                                cx,
                            );
                            v.complete_edit(result, cx);
                        });
                    }),
            )
        } else {
            root
        };
        if !self
            .target
            .as_ref()
            .is_some_and(PropertyTarget::is_parameter_mapping)
        {
            self.cursor_mapping = None;
        }
        if self.target.is_none() {
            self.rows = Arc::from([]);
            self.rows_key = None;
            self.scroll_key = None;
            self.scroll.reset(0);
            return root.into_any_element();
        }
        if self
            .target
            .as_ref()
            .is_some_and(|target| target.object.kind == zipzi_editor_core::ObjectKind::PhysicsGroup)
        {
            let summary = self.summary(cx);
            let physics = self.render_physics(window, cx);
            return root.child(summary).child(physics).into_any_element();
        }
        if self
            .target
            .as_ref()
            .is_some_and(PropertyTarget::is_parameter_mapping)
        {
            let parameters = doc.parameters();
            let summary = self.summary(cx);
            let mapping = self.render_parameter_mapping(parameters, window, cx);
            return root.child(summary).child(mapping).into_any_element();
        }
        self.sync_rows(&state.editor, document, doc, cx);
        let rows = self.rows.clone();
        let panel = cx.entity();
        let summary = self.summary(cx);
        root.child(summary)
            .child(
                div()
                    .id("object-properties")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .overflow_hidden()
                    .child(
                        list(self.scroll.clone(), move |index, window, cx| {
                            panel.update(cx, |this, cx| this.render_row(&rows[index], window, cx))
                        })
                        .size_full()
                        .py(compact::rem(compact::PADDING)),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
            .into_any_element()
    }
}
