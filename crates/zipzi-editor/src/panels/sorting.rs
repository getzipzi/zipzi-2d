//! Shared palette gestures. Core plans own collection rules and placement;
//! this view owns hit testing, feedback, hover expansion and scrolling.
use crate::{EditorView, authoring::AuthoringContext};
mod commands;
mod destination;
mod scroll;
pub(super) use commands::move_menu;
pub(crate) use commands::open_resource_destination;
use scroll::ScrollTarget;
pub(super) use scroll::{scroll_area, scroll_div};
mod reparent;
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::{prelude::*, *};
use std::{cell::Cell, rc::Rc, time::Duration};
use zipzi_editor_core::{
    DocumentId, ObjectKind, ObjectRef, PaletteMove, PaletteMovePlan,
    PalettePosition as DropPosition, PaletteProjection,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum SortItem {
    Tree {
        projection: PaletteProjection,
        object: ObjectRef,
    },
    TreeRoot {
        projection: PaletteProjection,
    },
    Parameter(String),
    Resource(ObjectRef),
    PhysicsGroup(ObjectRef),
    ResourceRoot {
        motion: bool,
    },
    Group(Option<String>),
}
impl SortItem {
    fn reference(&self) -> Option<ObjectRef> {
        match self {
            Self::Tree { object, .. } | Self::Resource(object) | Self::PhysicsGroup(object) => {
                Some(object.clone())
            }
            Self::Parameter(id) => Some(ObjectRef::new(ObjectKind::Parameter, id)),
            Self::Group(Some(id)) => Some(ObjectRef::new(ObjectKind::ParameterGroup, id)),
            _ => None,
        }
    }
    fn resource_family(&self) -> Option<bool> {
        match self {
            Self::Resource(o) => Some(matches!(
                o.kind,
                ObjectKind::MotionGroup | ObjectKind::MotionRegistration
            )),
            Self::ResourceRoot { motion } => Some(*motion),
            _ => None,
        }
    }
    fn resource(&self) -> bool {
        matches!(self, Self::Resource(_) | Self::ResourceRoot { .. })
    }
    fn projection(&self) -> PaletteProjection {
        match self {
            Self::Tree { projection, .. } | Self::TreeRoot { projection } => *projection,
            _ => PaletteProjection::Parameters,
        }
    }
}

/// A root destination remains available even when no ungrouped objects exist.
pub(super) fn root_drop_target(
    id: &'static str,
    state: &Entity<SortState>,
    item: SortItem,
    cx: &App,
) -> impl IntoElement {
    drop_target(
        div()
            .id(id)
            .test_support()
            .h(crate::ui::compact::rem(crate::ui::compact::ROW))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(crate::t!("editor.tree_drop_root")),
        state,
        item,
        None,
        cx,
    )
}

fn drop_position(
    source: &SortItem,
    target: &SortItem,
    pointer: Point<Pixels>,
    bounds: Bounds<Pixels>,
) -> DropPosition {
    if matches!(
        target,
        SortItem::TreeRoot { .. } | SortItem::Group(None) | SortItem::ResourceRoot { .. }
    ) {
        return DropPosition::Inside;
    }
    let container = matches!(target, SortItem::Resource(o) if o.kind == ObjectKind::MotionGroup && matches!(source, SortItem::Resource(s) if s.kind == ObjectKind::MotionRegistration))
        || matches!(target, SortItem::Group(Some(_)))
        || matches!(target, SortItem::Tree { projection:PaletteProjection::Organization, object } if object.kind == ObjectKind::Part)
        || matches!(target, SortItem::Tree { projection:PaletteProjection::Deformation, object } if matches!(object.kind, ObjectKind::Deformer | ObjectKind::Bone));
    let bone_parent = matches!((source,target),
        (SortItem::Tree { object:source,.. }, SortItem::Tree { object:target,.. })
        if source.kind == ObjectKind::Bone && target.kind == ObjectKind::Bone);
    if (container || bone_parent)
        && pointer.y >= bounds.top() + bounds.size.height * 0.25
        && pointer.y <= bounds.bottom() - bounds.size.height * 0.25
    {
        DropPosition::Inside
    } else if pointer.y < bounds.center().y {
        DropPosition::Before
    } else {
        DropPosition::After
    }
}

#[derive(Clone, PartialEq, Eq)]
struct PaletteDrag {
    document: DocumentId,
    source: SortItem,
}

enum SortPlan {
    Palette(PaletteMovePlan),
    BoneParent(zipzi_editor_core::BoneReparentPlan),
    Resource(zipzi_editor_core::AnimationLibraryPlan),
    Business(zipzi_editor_core::BusinessPlan),
}
impl SortPlan {
    fn is_noop(&self) -> bool {
        match self {
            Self::Palette(p) => p.is_noop(),
            Self::BoneParent(p) => p.is_noop(),
            Self::Resource(p) => p.is_noop(),
            Self::Business(p) => p.noop,
        }
    }
}
struct DragPreview {
    label: SharedString,
    reason: Option<String>,
}
impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .text_xs()
            .rounded_md()
            .shadow_md()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .child(self.label.clone())
            .when_some(self.reason.clone(), |element, reason| {
                element.child(
                    div()
                        .id("palette-drop-reason")
                        .test_support()
                        .text_color(cx.theme().muted_foreground)
                        .child(reason),
                )
            })
    }
}

pub(super) struct SortState {
    owner: WeakEntity<EditorView>,
    focus: FocusHandle,
    active: Option<PaletteDrag>,
    context: Option<AuthoringContext>,
    sources: Vec<ObjectRef>,
    // Cache one hover decision; numeric conversion runs only on release.
    cached: Option<(SortItem, DropPosition, Result<bool, String>)>,
    preview: Option<WeakEntity<DragPreview>>,
    hover: Option<(SortItem, DropPosition)>,
    hover_serial: u64,
    scroll: Option<(ScrollTarget, i32)>,
    scroll_task: Option<Task<()>>,
    _activation: Subscription,
    _before_draw: Subscription,
    #[cfg(test)]
    pub(super) plans_built: usize,
}
impl SortState {
    pub fn new(
        owner: WeakEntity<EditorView>,
        focus: FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| Self {
            owner,
            focus,
            active: None,
            context: None,
            sources: Vec::new(),
            cached: None,
            preview: None,
            hover: None,
            hover_serial: 0,
            scroll: None,
            scroll_task: None,
            #[cfg(test)]
            plans_built: 0,
            _activation: cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                if !window.is_window_active() {
                    this.cancel(window, cx);
                }
            }),
            _before_draw: {
                let state = cx.weak_entity();
                window.observe_before_draw(move |window, cx| {
                    if let Some(state) = state.upgrade()
                        && state.read(cx).active.is_some()
                    {
                        state.update(cx, |state, cx| state.reconcile(window, cx));
                    }
                })
            },
        })
    }
    fn allowed(&self, document: DocumentId, window: &mut Window, cx: &mut App) -> bool {
        !window.has_active_dialog(cx)
            && self.owner.upgrade().is_some_and(|owner| {
                let owner = owner.read(cx);
                owner.editor.active_id() == Some(document)
                    && !owner.modal
                    && !owner.editor.is_busy()
                    && !owner.editor.exiting()
            })
    }
    fn begin(
        &mut self,
        drag: PaletteDrag,
        preview: WeakEntity<DragPreview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear(cx);
        if !self.allowed(drag.document, window, cx) {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        if !owner.update(cx, |owner, cx| {
            owner.prepare_property_inputs(drag.document, window, cx)
        }) {
            return;
        }
        self.focus.focus(window, cx);
        let editor = &owner.read(cx).editor;
        let Some(source) = drag.source.reference() else {
            return;
        };
        self.sources = match &drag.source {
            SortItem::Tree { .. } => editor
                .document()
                .map(|document| &document.context().selections)
                .filter(|selection| selection.contains(&source))
                .cloned()
                .unwrap_or_else(|| vec![source]),
            _ => vec![source],
        };
        self.context = AuthoringContext::capture(editor);
        self.preview = Some(preview);
        self.active = Some(drag);
        cx.notify();
    }
    fn current(&self, drag: &PaletteDrag, window: &mut Window, cx: &mut App) -> bool {
        self.active.as_ref() == Some(drag)
            && self.allowed(drag.document, window, cx)
            && self.owner.upgrade().is_some_and(|owner| {
                AuthoringContext::capture(&owner.read(cx).editor) == self.context
            })
    }
    fn can_target(
        &mut self,
        drag: &PaletteDrag,
        target: &SortItem,
        position: DropPosition,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !self.current(drag, window, cx) {
            return false;
        }
        if drag.source.projection() != target.projection()
            || drag.source.resource_family() != target.resource_family()
            || matches!(drag.source, SortItem::PhysicsGroup(_))
                != matches!(target, SortItem::PhysicsGroup(_))
        {
            self.cached = Some((
                target.clone(),
                position,
                Err(crate::t!("authoring.move_collection").into_owned()),
            ));
            return false;
        }
        if self
            .cached
            .as_ref()
            .is_none_or(|(item, at, _)| item != target || *at != position)
        {
            #[cfg(test)]
            {
                self.plans_built += 1;
            }
            let owner = self.owner.upgrade().unwrap();
            let doc = owner.read(cx).editor.document().unwrap();
            let result = if matches!(drag.source, SortItem::PhysicsGroup(_)) {
                doc.plan_business(
                    &zipzi_editor_core::BusinessAction::ReorderPhysicsGroup(
                        self.sources[0].clone(),
                        target.reference().unwrap(),
                        position,
                    ),
                    String::new(),
                )
                .map(|plan| !plan.noop)
            } else if drag.source.resource() {
                doc.plan_animation_resource_move(
                    &self.sources[0],
                    target.reference().as_ref(),
                    position,
                )
                .map(|plan| !plan.is_noop())
            } else {
                let request = PaletteMove {
                    projection: drag.source.projection(),
                    sources: self.sources.clone(),
                    target: target.reference(),
                    position,
                };
                match doc.palette_deformation_move_support(&request) {
                    Ok(Some(support)) => {
                        Ok(support != zipzi_core::document::ReparentSupport::NoChange)
                    }
                    Ok(None) => doc.plan_palette_move(request).map(|plan| !plan.is_noop()),
                    Err(error) => Err(error),
                }
            }
            .map_err(|error| move_error(&error));
            self.cached = Some((target.clone(), position, result));
        }
        self.cached
            .as_ref()
            .is_some_and(|(_, _, result)| result.as_ref().is_ok_and(|available| *available))
    }
    fn feedback(&self, reason: Option<String>, cx: &mut App) {
        if let Some(preview) = &self.preview {
            let _ = preview.update(cx, |preview, cx| {
                if preview.reason != reason {
                    preview.reason = reason;
                    cx.notify();
                }
            });
        }
    }
    fn clear(&mut self, cx: &mut Context<Self>) {
        let changed = self.active.take().is_some() || self.hover.is_some();
        self.hover = None;
        self.hover_serial += 1;
        self.context = None;
        self.sources.clear();
        self.cached = None;
        self.preview = None;
        self.scroll = None;
        self.scroll_task = None;
        if changed {
            cx.notify();
        }
    }
    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.is_some() {
            cx.stop_active_drag(window);
            self.clear(cx);
        }
    }
    fn reconcile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = &self.active {
            if !cx.has_active_drag() {
                self.clear(cx);
            } else if !self.current(drag, window, cx) {
                self.cancel(window, cx);
            }
        }
    }
    fn drop(
        &mut self,
        drag: &PaletteDrag,
        target: &SortItem,
        position: DropPosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_target(drag, target, position, window, cx) {
            self.clear(cx);
            return;
        }
        let Some(context) = self.context else {
            return;
        };
        if matches!(drag.source, SortItem::PhysicsGroup(_)) {
            let action = zipzi_editor_core::BusinessAction::ReorderPhysicsGroup(
                self.sources[0].clone(),
                target.reference().unwrap(),
                position,
            );
            self.clear(cx);
            if let Some(owner) = self.owner.upgrade() {
                owner.update(cx, |state, cx| {
                    state.run_business_action(context, action, window, cx)
                });
            }
            return;
        }
        if drag.source.resource() {
            let source = self.sources[0].clone();
            self.clear(cx);
            if let Some(owner) = self.owner.upgrade() {
                owner.update(cx, |state, cx| {
                    state.run_animation_action(
                        context,
                        crate::authoring::animation::AnimationAction::Move(
                            source,
                            target.reference(),
                            position,
                        ),
                        window,
                        cx,
                    )
                });
            }
            return;
        }
        let request = PaletteMove {
            projection: drag.source.projection(),
            sources: self.sources.clone(),
            target: target.reference(),
            position,
        };
        self.clear(cx);
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |owner, cx| {
                let reveal = request.sources.last().cloned();
                let projection = request.projection;
                let result = owner.execute_authoring(context, window, cx, |editor, document| {
                    // Replan on release, then let the SDK revalidate the version.
                    let plan = editor.document().unwrap().plan_palette_move(request)?;
                    editor.execute_palette_move(document, &plan)
                });
                match result {
                    Ok(result) => {
                        if let Some(object) = reveal {
                            let followup = owner.present_authoring_result(
                                drag.document,
                                &result,
                                crate::authoring::AuthoringPresentation::Moved {
                                    object,
                                    projection,
                                },
                                window,
                                cx,
                            );
                            owner.complete_edit(followup.map(|_| ()), cx);
                        }
                        owner.redraw(cx);
                    }
                    Err(error) => {
                        owner.set_edit_error(crate::authoring::authoring_error(&error), cx)
                    }
                }
            });
        }
    }
}

pub(super) fn drag_source<E: StatefulInteractiveElement + FluentBuilder + Styled>(
    element: E,
    state: &Entity<SortState>,
    document: DocumentId,
    source: SortItem,
    label: String,
    enabled: bool,
) -> E {
    let state = state.clone();
    element.when(enabled, |element| {
        element.on_drag(
            PaletteDrag { document, source },
            move |drag, _, window, cx| {
                let preview = cx.new(|_| DragPreview {
                    label: label.clone().into(),
                    reason: None,
                });
                state.update(cx, |state, cx| {
                    state.begin(drag.clone(), preview.downgrade(), window, cx)
                });
                // GPUI installs the active drag after this callback returns.
                let pending = state.clone();
                window.defer(cx, move |window, cx| {
                    if pending.read(cx).active.is_none() {
                        cx.stop_active_drag(window);
                    } else {
                        cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
                    }
                });
                preview
            },
        )
    })
}

pub(super) type ExpandTarget = Rc<dyn Fn(&SortItem, &mut Window, &mut App)>;

pub(super) fn drop_target<
    E: StatefulInteractiveElement + Styled + ParentElement + FluentBuilder,
>(
    element: E,
    state: &Entity<SortState>,
    target: SortItem,
    expand: Option<ExpandTarget>,
    cx: &App,
) -> E {
    let hovered = state
        .read(cx)
        .hover
        .as_ref()
        .filter(|(item, _)| item == &target)
        .map(|(_, position)| *position);
    let checking = state.clone();
    let checking_target = target.clone();
    let moving = state.clone();
    let moving_target = target.clone();
    let dropping = state.clone();
    let expand_on_drop = expand.clone();
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let measuring = bounds.clone();
    let checking_bounds = bounds.clone();
    element
        .relative()
        .child(
            canvas(move |bounds, _, _| measuring.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .can_drop(move |value, window, cx| {
            value.downcast_ref::<PaletteDrag>().is_some_and(|drag| {
                checking.update(cx, |state, cx| {
                    let position = drop_position(
                        &drag.source,
                        &checking_target,
                        window.mouse_position(),
                        checking_bounds.get(),
                    );
                    checking_bounds.get().contains(&window.mouse_position())
                        && state.can_target(drag, &checking_target, position, window, cx)
                })
            })
        })
        .on_drag_move(move |event: &DragMoveEvent<PaletteDrag>, window, cx| {
            moving.update(cx, |state, cx| {
                let drag = event.drag(cx).clone();
                let position = drop_position(
                    &drag.source,
                    &moving_target,
                    event.event.position,
                    event.bounds,
                );
                let hover = if event.bounds.contains(&event.event.position)
                    && state.can_target(&drag, &moving_target, position, window, cx)
                {
                    Some((moving_target.clone(), position))
                } else {
                    None
                };
                if event.bounds.contains(&event.event.position) {
                    let reason = state
                        .cached
                        .as_ref()
                        .filter(|(item, at, _)| item == &moving_target && *at == position)
                        .and_then(|(_, _, result)| result.as_ref().err())
                        .cloned();
                    state.feedback(reason, cx);
                } else if state
                    .cached
                    .as_ref()
                    .is_some_and(|(item, _, _)| item == &moving_target)
                {
                    state.feedback(None, cx);
                }
                // Other rows receive move events too; only clear this row's own target.
                if hover.is_none()
                    && state
                        .hover
                        .as_ref()
                        .is_none_or(|(item, _)| item != &moving_target)
                {
                    return;
                }
                if state.hover != hover {
                    state.hover = hover.clone();
                    state.hover_serial += 1;
                    let hover_serial = state.hover_serial;
                    cx.notify();
                    if let (Some((item, DropPosition::Inside)), Some(expand)) =
                        (hover, expand.clone())
                    {
                        cx.spawn_in(window, async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(600))
                                .await;
                            _ = this.update_in(cx, |state, window, cx| {
                                if cx.has_active_drag()
                                    && state.hover_serial == hover_serial
                                    && state.hover == Some((item.clone(), DropPosition::Inside))
                                {
                                    expand(&item, window, cx);
                                }
                            });
                        })
                        .detach();
                    }
                }
            });
        })
        .on_drop(move |drag: &PaletteDrag, window, cx| {
            // Scrolling can move another row under a stationary pointer.
            let position =
                drop_position(&drag.source, &target, window.mouse_position(), bounds.get());
            dropping.update(cx, |state, cx| {
                let allowed = state.can_target(drag, &target, position, window, cx);
                state.drop(drag, &target, position, window, cx);
                if allowed && position == DropPosition::Inside {
                    if let Some(expand) = &expand_on_drop {
                        expand(&target, window, cx);
                    }
                }
            })
        })
        .when_some(hovered, |element, position| {
            let color = cx.theme().primary;
            element.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .when(position == DropPosition::Inside, |line| {
                        line.top_0().bottom_0().border_1()
                    })
                    .when(position == DropPosition::Before, |line| {
                        line.top_0().h(px(2.)).bg(color)
                    })
                    .when(position == DropPosition::After, |line| {
                        line.bottom_0().h(px(2.)).bg(color)
                    })
                    .border_color(color),
            )
        })
}

pub(super) fn panel_actions<E: StatefulInteractiveElement>(
    element: E,
    state: &Entity<SortState>,
) -> E {
    let keyboard = state.clone();
    let state = state.clone();
    element
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" && keyboard.read(cx).active.is_some() {
                keyboard.update(cx, |state, cx| state.cancel(window, cx));
                cx.stop_propagation();
            }
        })
        .capture_action(move |action: &crate::actions::RunCommand, window, cx| {
            if action.id == zipzi_editor_core::CommandId::CancelProperty
                && state.read(cx).active.is_some()
            {
                state.update(cx, |state, cx| state.cancel(window, cx));
                cx.stop_propagation();
            }
        })
}

fn move_error(error: &anyhow::Error) -> String {
    crate::authoring::authoring_error(error)
}
