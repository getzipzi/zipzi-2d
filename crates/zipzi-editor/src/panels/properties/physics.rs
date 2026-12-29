//! Compact vertical physics authoring and presented-frame inspection.
mod controls;
mod drawing;
mod table;
use super::{PropertiesPanel, property_group_button};
use crate::EditorView;
use crate::properties::InspectorTarget;
use crate::properties::physics::NumberField;
use crate::t;
use crate::ui::compact;
use controls::{NumberControl, SelectControl, SelectField};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable, WindowExt,
    button::{Button, ButtonVariants},
};
use gpui_kit::component::{
    input::{InputEvent, InputState},
    select::{SearchableVec, SelectState},
};
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;
use zipzi_core::{
    document::{PhysicsAsset, PhysicsEdit, PhysicsSetting},
    physics::PhysicsAxis,
};
use zipzi_editor_core::{DocumentId, EditingContextToken};

#[derive(Default)]
struct PhysicsState {
    context: Option<EditingContextToken>,
    group: String,
    input: usize,
    output: usize,
    node: usize,
    input_id: Option<String>,
    output_id: Option<String>,
    node_id: Option<String>,
    numbers: HashMap<String, NumberControl>,
    selects: HashMap<SelectField, SelectControl>,
    epoch: u64,
    error: Option<String>,
    drawing: drawing::DrawingState,
    scroll: ScrollHandle,
}
pub(super) struct PhysicsInspectorView {
    parent: WeakEntity<PropertiesPanel>,
    owner: WeakEntity<EditorView>,
    physics: PhysicsState,
    focus: FocusHandle,
}

impl PhysicsInspectorView {
    pub(super) fn new(
        owner: WeakEntity<EditorView>,
        parent: WeakEntity<PropertiesPanel>,
        focus: FocusHandle,
    ) -> Self {
        Self {
            owner,
            parent,
            physics: PhysicsState::default(),
            focus,
        }
    }

    fn target(&self, cx: &App) -> Option<InspectorTarget> {
        let parent = self.parent.upgrade()?;
        let panel = parent.read(cx);
        panel
            .target
            .as_ref()
            .filter(|target| {
                matches!(
                    target.subject,
                    crate::properties::InspectorSubject::PhysicsGroup
                )
            })
            .cloned()
    }

    fn physics_allowed(&self, epoch: u64, window: &mut Window, cx: &mut App) -> bool {
        self.physics_preview_allowed(epoch, window, cx)
            && self.owner.upgrade().is_some_and(|o| {
                o.read(cx).editor.edit_target() == zipzi_editor_core::EditTarget::Setup
            })
    }

    fn physics_preview_allowed(&self, epoch: u64, window: &mut Window, cx: &mut App) -> bool {
        self.physics.epoch == epoch
            && !window.has_active_dialog(cx)
            && self
                .parent
                .upgrade()
                .zip(self.owner.upgrade())
                .is_some_and(|(parent, owner)| {
                    let panel = parent.read(cx);
                    let owner = owner.read(cx);
                    panel.visible
                        && !owner.modal
                        && !owner.editor.is_busy()
                        && !owner.editor.exiting()
                        && self.target(cx).is_some()
                        && panel.resolved_target(&owner.editor) == panel.target
                        && self.physics.context.is_some_and(|context| {
                            owner.editor.editing_context_token_valid(context)
                        })
                })
    }
    fn physics_asset(&self, cx: &App) -> Option<PhysicsAsset> {
        self.owner
            .upgrade()?
            .read(cx)
            .editor
            .document()?
            .physics_definition()
            .map(|asset| asset.as_ref().clone())
    }
    fn physics_cancel(&mut self, cx: &mut Context<Self>) {
        let _ = self.parent.update(cx, |panel, cx| panel.cancel_preview(cx));
    }
    fn physics_clear_controls(&mut self) {
        self.physics.epoch += 1;
        self.physics.numbers.clear();
        self.physics.selects.clear();
        self.physics.error = None;
    }
    fn physics_group(&mut self, group: String, cx: &mut Context<Self>) {
        self.physics_clear_controls();
        self.physics.group = group.clone();
        self.physics.input = 0;
        self.physics.output = 0;
        self.physics.node = 1;
        self.physics.input_id = None;
        self.physics.output_id = None;
        self.physics.node_id = None;
        self.physics.drawing = Default::default();
        cx.notify();
    }
    fn physics_remember_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(asset) = self.physics_asset(cx) {
            if let Some(rig) = asset
                .data
                .settings
                .iter()
                .find(|g| g.id == self.physics.group)
            {
                self.physics.input_id = rig.inputs.get(self.physics.input).map(|e| e.id.clone());
                self.physics.output_id = rig.outputs.get(self.physics.output).map(|e| e.id.clone());
                self.physics.node_id = rig.vertices.get(self.physics.node).map(|e| e.id.clone());
            }
        }
    }
    fn physics_inspect_child(&self, object: zipzi_editor_core::ObjectRef, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |v, cx| {
            if let Some(document) = v.editor.active_id() {
                let _ = v.editor.inspect_authoring_object(document, object);
                v.redraw(cx);
            }
        });
    }
    fn physics_apply(&mut self, intent: PhysicsEdit, cx: &mut Context<Self>) -> bool {
        self.physics_cancel(cx);
        let Some(context) = self.physics.context else {
            return false;
        };
        let result = self
            .owner
            .update(cx, |owner, cx| {
                let result = (|| {
                    anyhow::ensure!(
                        owner.editor.editing_context_token_valid(context) && !owner.modal,
                        "Physics context changed"
                    );
                    let plan = owner
                        .editor
                        .plan_physics_authoring(context.document, intent)?;
                    owner
                        .editor
                        .execute_physics_authoring(context.document, &plan)?;
                    Ok(())
                })();
                owner.presentation.animation_anchor = None;
                owner.redraw(cx);
                result
            })
            .unwrap_or_else(|e| Err(e.into()));
        let succeeded = result.is_ok();
        self.physics.error = result.err().map(|e: anyhow::Error| e.to_string());
        cx.notify();
        succeeded
    }
    fn change_physics_sharing(&mut self, source: Option<String>, cx: &mut Context<Self>) {
        self.physics_cancel(cx);
        let Some(context) = self.physics.context else {
            return;
        };
        let group = self.physics.group.clone();
        let result = self
            .owner
            .update(cx, |v, cx| -> anyhow::Result<()> {
                anyhow::ensure!(
                    v.editor.editing_context_token_valid(context) && !v.modal,
                    "Physics context changed"
                );
                v.editor
                    .change_physics_sharing(context.document, group, source)?;
                v.presentation.animation_anchor = None;
                v.redraw(cx);
                Ok(())
            })
            .unwrap_or_else(|e| Err(e.into()));
        self.physics.error = result.err().map(|e| e.to_string());
        cx.notify();
    }

    fn physics_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut zipzi_editor_core::Editor, DocumentId) -> anyhow::Result<()>,
    ) {
        if !self.physics_preview_allowed(self.physics.epoch, window, cx) {
            return;
        }
        self.physics_cancel(cx);
        let Some(context) = self.physics.context else {
            return;
        };
        let result = self
            .owner
            .update(cx, |owner, cx| {
                let result = change(&mut owner.editor, context.document);
                owner.presentation.animation_anchor = None;
                owner.redraw(cx);
                result
            })
            .unwrap_or_else(|e| Err(e.into()));
        self.physics.error = result.err().map(|e| e.to_string());
        window.focus(&self.focus, cx);
        cx.notify();
    }
    fn physics_button(
        &self,
        id: &'static str,
        icon: IconName,
        label: String,
        disabled: bool,
    ) -> Button {
        compact::header_button(
            Button::new(id)
                .icon(icon)
                .ghost()
                .tooltip(label.clone())
                .accessibility_label(label),
        )
        .disabled(disabled)
    }
    fn is_collapsed(&self, key: &str, cx: &App) -> bool {
        self.parent
            .upgrade()
            .is_some_and(|panel| panel.read(cx).collapsed.contains(key))
    }

    fn physics_section(&self, key: &'static str, label: String, cx: &Context<Self>) -> AnyElement {
        let parent = self.parent.clone();
        div()
            .id(SharedString::from(format!("physics-fold-{key}")))
            .test_support()
            .w_full()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                property_group_button(key, label, self.is_collapsed(key, cx), cx)
                    .h(compact::rem(compact::HEADER_CONTROL))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let _ = parent.update(cx, |panel, cx| {
                            if !panel.collapsed.remove(key) {
                                panel.collapsed.insert(key.into());
                            }
                            cx.notify();
                        });
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
    fn physics_note(&self, text: impl Into<SharedString>, cx: &App) -> Div {
        div()
            .text_size(compact::rem(compact::CAPTION))
            .text_color(cx.theme().muted_foreground)
            .child(text.into())
    }
}

impl Render for PhysicsInspectorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let context = owner.read(cx).editor.editing_context_token();
        if self.physics.context != context {
            self.physics_clear_controls();
            self.physics.context = context;
            self.physics.group.clear();
            self.physics.drawing = Default::default();
        }
        let disabled = !self.physics_allowed(self.physics.epoch, window, cx);
        let preview_disabled = !self.physics_preview_allowed(self.physics.epoch, window, cx);
        let mut body = div()
            .id("physics-properties")
            .test_support()
            .track_focus(&self.focus)
            .key_context("ZipziDocument")
            .on_action(cx.listener(
                |this, _: &gpui_kit::component::dialog::Cancel, window, cx| {
                    if this
                        .parent
                        .upgrade()
                        .is_some_and(|panel| panel.read(cx).preview.is_some())
                    {
                        this.physics_cancel(cx);
                        window.focus(&this.focus, cx);
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                },
            ))
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.physics.scroll)
            .p(compact::rem(compact::PADDING))
            .flex()
            .flex_col()
            .gap(compact::rem(4.))
            .text_size(compact::rem(compact::BODY));
        let Some(document) = owner.read(cx).editor.document() else {
            return body.child(t!("editor.welcome")).into_any_element();
        };
        let Some(asset) = document.physics_definition() else {
            return compact::scroll_frame(body, &self.physics.scroll).into_any_element();
        };
        let selected = self.target(cx).map(|target| target.object);
        let group = selected.and_then(|object| {
            asset
                .data
                .settings
                .iter()
                .find(|rig| {
                    object
                        == zipzi_editor_core::ObjectRef::new(
                            zipzi_editor_core::ObjectKind::PhysicsGroup,
                            rig.id.clone(),
                        )
                })
                .map(|rig| rig.id.clone())
        });
        let Some(group) = group else {
            return compact::scroll_frame(body, &self.physics.scroll).into_any_element();
        };
        if self.physics.group != group {
            self.physics_group(group, cx);
        }
        if let Ok(name) = self.parent.update(cx, |panel, cx| {
            panel.render_inline_field(crate::properties::physics::NAME.key, window, cx)
        }) {
            body = body.child(name);
        }
        let editor = &owner.read(cx).editor;
        let animation = editor.animation().unwrap();
        let manual = animation.physics_preview.manual
            && (editor.is_setup_target() || !editor.cursor_physics_active());
        let physics_enabled = animation.preview_effects().physics;
        let manual_parameters = manual.then(|| {
            let mut parameters = owner.read(cx).editor.document().unwrap().parameters();
            for parameter in &mut parameters {
                parameter.value = animation
                    .physics_preview
                    .manual_value(&parameter.id, parameter.default_value);
            }
            parameters
        });
        let snapshot = owner.read(cx).displayed_animation();
        // Retained canvas images can predate a candidate; never label their traces
        // as current-configuration observations while a replacement is pending.
        let current = animation.presented.is_some();
        let trace = snapshot
            .filter(|_| current && physics_enabled)
            .and_then(|s| s.physics.iter().find(|r| r.id == self.physics.group))
            .cloned();
        let final_values = snapshot
            .filter(|_| current)
            .map(|s| s.parameters.clone())
            .unwrap_or_default();
        if !physics_enabled {
            body = body.child(self.physics_note(t!("physics.preview_disabled").into_owned(), cx));
        }
        body = body.child(
            div()
                .flex()
                .gap(compact::rem(4.))
                .min_w_0()
                .child(
                    self.physics_note(t!("physics.model_scope").into_owned(), cx)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    div()
                        .id("animation-physics-fps")
                        .test_support()
                        .aria_label(asset.data.meta.fps.map_or_else(
                            || t!("workspace.resource_default").into_owned(),
                            |fps| format!("{fps:.1} fps"),
                        ))
                        .flex_shrink_0()
                        .text_size(compact::rem(compact::CAPTION))
                        .child(asset.data.meta.fps.map_or_else(
                            || t!("workspace.resource_default").into_owned(),
                            |fps| format!("{fps:.1} fps"),
                        )),
                ),
        );
        let Some((rig_index, rig)) = asset
            .data
            .settings
            .iter()
            .enumerate()
            .find(|(_, r)| r.id == self.physics.group)
        else {
            return compact::scroll_frame(body, &self.physics.scroll).into_any_element();
        };
        if let Some(object) = owner
            .read(cx)
            .editor
            .active_inspection()
            .and_then(|i| i.object())
        {
            match object.kind {
                zipzi_editor_core::ObjectKind::PhysicsInput => {
                    self.physics.input_id = Some(object.id)
                }
                zipzi_editor_core::ObjectKind::PhysicsOutput => {
                    self.physics.output_id = Some(object.id)
                }
                zipzi_editor_core::ObjectKind::PhysicsNode => {
                    self.physics.node_id = Some(object.id)
                }
                _ => {}
            }
        }
        if let Some(i) = self
            .physics
            .input_id
            .as_ref()
            .and_then(|id| rig.inputs.iter().position(|e| &e.id == id))
        {
            self.physics.input = i;
        }
        if let Some(i) = self
            .physics
            .output_id
            .as_ref()
            .and_then(|id| rig.outputs.iter().position(|e| &e.id == id))
        {
            self.physics.output = i;
        }
        if let Some(i) = self
            .physics
            .node_id
            .as_ref()
            .and_then(|id| rig.vertices.iter().position(|e| &e.id == id))
        {
            self.physics.node = i;
        }
        self.physics.input = self.physics.input.min(rig.inputs.len().saturating_sub(1));
        self.physics.output = self.physics.output.min(rig.outputs.len().saturating_sub(1));
        self.physics.node = self.physics.node.min(rig.vertices.len().saturating_sub(1));
        self.physics.input_id = rig.inputs.get(self.physics.input).map(|e| e.id.clone());
        self.physics.output_id = rig.outputs.get(self.physics.output).map(|e| e.id.clone());
        self.physics.node_id = rig.vertices.get(self.physics.node).map(|e| e.id.clone());
        if asset.data.settings.len() > 1 {
            let model = owner
                .read(cx)
                .editor
                .document()
                .unwrap()
                .skeletal_document();

            let links = model.physics_links();
            let root = links.get(&rig.id).unwrap_or(&rig.id);
            let locked = |g: &PhysicsSetting| {
                model.editor_state().get(&asset.id).locked
                    || g.entity_ids().any(|id| model.editor_state().get(id).locked)
            };
            let label = |g: &PhysicsSetting| {
                let name = group_name(&asset, &g.id);
                if locked(g) {
                    format!("{} · {}", name, t!("physics.locked_use"))
                } else {
                    name.to_owned()
                }
            };
            let peers = asset
                .data
                .settings
                .iter()
                .filter(|g| links.get(&g.id).unwrap_or(&g.id) == root)
                .map(|g| label(g))
                .collect::<Vec<_>>();
            if peers.len() > 1 {
                let epoch = self.physics.epoch;
                let group = rig.id.clone();
                body = body
                    .child(self.physics_note(
                        format!("{}  {}", t!("physics.shared_with"), peers.join(" · ")),
                        cx,
                    ))
                    .child(
                        compact::header_button(Button::new("physics-detach-rig"))
                            .label(t!("physics.detach_rig"))
                            .disabled(disabled || locked(rig))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.physics.group == group
                                    && this.physics_allowed(epoch, window, cx)
                                {
                                    this.change_physics_sharing(None, cx);
                                }
                            })),
                    );
            } else {
                let choices = asset
                    .data
                    .settings
                    .iter()
                    .filter(|g| {
                        g.id != rig.id
                            && g.inputs.len() == rig.inputs.len()
                            && g.vertices.len() == rig.vertices.len()
                            && !links.contains_key(&g.id)
                    })
                    .map(|g| (g.id.clone(), label(g)))
                    .collect::<Vec<_>>();
                if !choices.is_empty() {
                    body = body.child(self.physics_select(
                        SelectField::SharedRig,
                        choices,
                        String::new(),
                        t!("physics.share_rig").into_owned(),
                        disabled || locked(rig),
                        window,
                        cx,
                    ));
                }
            }
        }
        let targets: Vec<_> = asset
            .data
            .settings
            .iter()
            .flat_map(|g| {
                g.inputs
                    .iter()
                    .map(|v| &v.source)
                    .chain(g.outputs.iter().map(|v| &v.destination))
            })
            .collect::<Vec<_>>();
        let unconfigured = targets
            .iter()
            .filter(|t| matches!(t, zipzi_core::document::PhysicsTarget::Unspecified))
            .count();
        let unresolved = targets
            .iter()
            .filter_map(|t| match t {
                zipzi_core::document::PhysicsTarget::Unresolved { runtime_id } => {
                    Some(runtime_id.as_str())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        if unconfigured > 0 {
            body = body.child(
                div()
                    .id("physics-unconfigured")
                    .test_support()
                    .text_color(cx.theme().warning)
                    .child(t!("physics.unconfigured", count = unconfigured).into_owned()),
            );
        }
        if !unresolved.is_empty() {
            body = body.child(
                div()
                    .id("physics-unresolved")
                    .test_support()
                    .text_color(cx.theme().danger)
                    .child(t!("physics.unresolved", ids = unresolved.join(", ")).into_owned()),
            );
        }
        body = body.child(self.physics_section(
            "physics-inputs",
            t!("workspace.physics_inputs").into_owned(),
            cx,
        ));
        if !self.is_collapsed("physics-inputs", cx) {
            body = body.child(self.physics_channel_actions(
                false,
                manual,
                disabled,
                preview_disabled,
                cx,
            ));
            body = body.child(self.physics_table(
                false,
                &asset,
                rig_index,
                trace.as_ref(),
                &final_values,
                manual_parameters.as_deref(),
                window,
                cx,
            ));
            body = body.child(self.physics_section(
                "physics-normalization",
                t!("physics.normalization").into_owned(),
                cx,
            ));
            if !self.is_collapsed("physics-normalization", cx) {
                body = body.child(
                    div()
                        .flex()
                        .gap(compact::rem(4.))
                        .child(
                            self.physics_note(t!("physics.position").into_owned(), cx)
                                .flex_1(),
                        )
                        .child(
                            self.physics_note(t!("physics.angle").into_owned(), cx)
                                .flex_1(),
                        ),
                );
                for (n, label) in [
                    (0, "physics.minimum"),
                    (1, "physics.center"),
                    (2, "physics.maximum"),
                ] {
                    let mut row = div().flex().items_center().gap(compact::rem(4.)).min_w_0();
                    for angle in [false, true] {
                        row = row.child(div().flex_1().min_w_0().child(self.physics_number(
                            NumberField::Normalization(angle, n),
                            t!(label).into_owned(),
                            rig,
                            window,
                            cx,
                        )));
                    }
                    body = body.child(row);
                }
                body = body
                    .child(self.physics_note(t!("physics.normalization_hint").into_owned(), cx));
            }
        }
        body =
            body.child(self.physics_section("physics-chain", t!("physics.chain").into_owned(), cx));
        if !self.is_collapsed("physics-chain", cx) {
            let mut settings = div()
                .flex()
                .flex_col()
                .gap(compact::rem(3.))
                .id("physics-pendulum-settings")
                .test_support()
                .flex_1()
                .min_w_0()
                .child(self.physics_particle_actions(rig, disabled, cx));
            if (1..rig.vertices.len()).contains(&self.physics.node) {
                for (field, label) in [
                    "physics.length",
                    "physics.mobility",
                    "physics.delay",
                    "physics.acceleration",
                ]
                .into_iter()
                .enumerate()
                {
                    settings = settings.child(self.physics_number(
                        NumberField::Vertex(self.physics.node, field),
                        t!(label).into_owned(),
                        rig,
                        window,
                        cx,
                    ));
                }
            }
            let choices = asset
                .data
                .settings
                .iter()
                .flat_map(|r| {
                    let name = group_name(&asset, &r.id).to_owned();
                    r.vertices
                        .iter()
                        .enumerate()
                        .skip(1)
                        .map(move |(i, node)| (node.id.clone(), format!("{name} · {i}")))
                })
                .collect();
            settings = settings.child(self.physics_select(
                SelectField::Reuse,
                choices,
                String::new(),
                t!("physics.reuse").into_owned(),
                disabled || self.physics.node == 0,
                window,
                cx,
            ));
            let canvas =
                self.physics_chain(rig, trace.as_ref(), manual, disabled, preview_disabled, cx);
            body = body.child(
                div()
                    .id("physics-pendulum-layout")
                    .flex()
                    .items_stretch()
                    .gap(compact::rem(6.))
                    .min_w_0()
                    .child(settings)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .relative()
                            .child(div().absolute().inset_0().child(canvas)),
                    ),
            );
        }
        body = body.child(self.physics_section(
            "physics-outputs",
            t!("workspace.physics_outputs").into_owned(),
            cx,
        ));
        if !self.is_collapsed("physics-outputs", cx) {
            body = body.child(self.physics_channel_actions(
                true,
                manual,
                disabled,
                preview_disabled,
                cx,
            ));
            body = body.child(self.physics_table(
                true,
                &asset,
                rig_index,
                trace.as_ref(),
                &final_values,
                None,
                window,
                cx,
            ));
            if let Some(output) = rig.outputs.get(self.physics.output) {
                if rig.node_index(&output.node_id) == Some(0) || output.kind != PhysicsAxis::Angle {
                    body = body.child(
                        self.physics_note(
                            if rig.node_index(&output.node_id) == Some(0) {
                                t!("physics.root_output")
                            } else {
                                t!("physics.translation_output")
                            }
                            .into_owned(),
                            cx,
                        ),
                    );
                }
                if let Some(result) = trace
                    .as_ref()
                    .and_then(|trace| {
                        trace
                            .output_ids
                            .iter()
                            .position(|id| id == &output.id)
                            .and_then(|slot| trace.outputs.get(slot))
                    })
                    .and_then(Option::as_ref)
                {
                    if result.clamped {
                        body =
                            body.child(self.physics_note(t!("physics.clamped").into_owned(), cx));
                    }
                }
            }
        }
        body = body.child(self.physics_section(
            "physics-global",
            t!("physics.global").into_owned(),
            cx,
        ));
        if !self.is_collapsed("physics-global", cx) {
            body = body
                .child(self.physics_number(
                    NumberField::Fps,
                    t!("workspace.frame_rate").into_owned(),
                    rig,
                    window,
                    cx,
                ))
                .child(self.physics_note(t!("physics.fps_hint").into_owned(), cx))
                .child(self.physics_note(t!("physics.forces_hint").into_owned(), cx));
        }
        if let Some(error) = &self.physics.error {
            body = body.child(
                div()
                    .id("physics-error")
                    .test_support()
                    .text_color(cx.theme().danger)
                    .child(error.clone()),
            );
        }
        compact::scroll_frame(body, &self.physics.scroll).into_any_element()
    }
}

pub(crate) fn group_name<'a>(asset: &'a PhysicsAsset, id: &'a str) -> &'a str {
    asset
        .data
        .meta
        .dictionary
        .iter()
        .find(|entry| entry.id == id)
        .map_or(id, |entry| entry.name.as_str())
}
