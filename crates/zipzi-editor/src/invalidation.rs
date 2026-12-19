//! Window-scoped projection changes consumed by displayed dock panels.
use crate::{EditorView, docking::DockWorkspace};
use gpui_kit::{prelude::*, *};
use zipzi_editor_core::{DocumentId, EditingContextToken, ObjectRef, PanelKind};

#[derive(Clone, Copy)]
enum Change {
    Document,
    Selection,
    ParameterRows,
    Structure,
    ObjectNames,
    TreeState,
    Appearance,
    MotionChannels,
    ExpressionPreview,
    PropertyValues,
    PosePreview,
    Workspace,
    Modal,
    Settings,
}

#[derive(Default)]
pub(super) struct InvalidationState {
    revisions: Option<Revisions>,
    selection: Vec<ObjectRef>,
    parameter_rows: Vec<zipzi_editor_core::ParameterRowId>,
    parameter_search: String,
    inspected: Option<ObjectRef>,
    focus: Option<ObjectRef>,
    binding: Option<ObjectRef>,
    expression_preview: (bool, Option<String>, Vec<String>),
    displayed: PanelSet,
}

#[derive(PartialEq, Eq)]
struct Revisions {
    document: Option<DocumentId>,
    editing: Option<EditingContextToken>,
    workspace: u64,
    model: Option<u64>,
    tree: Option<u64>,
    tree_editable: bool,
    properties: Option<u64>,
    pose: Option<u64>,
    inspection: Option<zipzi_editor_core::InspectionContextToken>,
    motion: Option<(u64, u32, u32, bool)>,
    modal: bool,
    locale: String,
    theme: crate::theme::ColorTheme,
    scale: u32,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PanelSet(u32);

impl PanelSet {
    fn insert(&mut self, panel: PanelKind) {
        self.0 |= 1 << panel as u32;
    }

    fn contains(self, panel: PanelKind) -> bool {
        self.0 & (1 << panel as u32) != 0
    }

    fn displayed(dock: Option<&DockWorkspace>, visible: bool, cx: &App) -> Self {
        let mut displayed = Self::default();
        if let Some(dock) = dock.filter(|_| visible) {
            for spec in zipzi_editor_core::PANELS {
                if dock.displayed(spec.kind, cx) {
                    displayed.insert(spec.kind);
                }
            }
        }
        displayed
    }
}

pub(crate) struct EditorInvalidation {
    changes: u16,
    revealed: PanelSet,
    hidden: PanelSet,
    displayed: PanelSet,
    scoped: Option<ScopedChange>,
}

pub(crate) enum ScopedChange {
    TreeState {
        locking: bool,
        inspector_changed: bool,
    },
    MotionCandidate,
    AnimationFrame {
        parameters: bool,
        timeline: bool,
        inspector: bool,
        expressions: bool,
    },
}

impl EventEmitter<EditorInvalidation> for EditorView {}

impl EditorInvalidation {
    fn insert(&mut self, change: Change) {
        self.changes |= 1 << change as u16;
    }

    fn includes(&self, change: Change) -> bool {
        self.changes & (1 << change as u16) != 0
    }

    pub(crate) fn refreshes(&self, panel: PanelKind) -> bool {
        use Change::*;
        use PanelKind::*;
        if !self.displayed.contains(panel) {
            return false;
        }
        match self.scoped {
            Some(ScopedChange::TreeState {
                locking,
                inspector_changed,
            }) => {
                return match panel {
                    PartsTree | Deformers | BoneTree | DrawOrder => true,
                    Constraints | FunctionEditor | Parameters => locking,
                    Properties => inspector_changed,
                    _ => false,
                };
            }
            Some(ScopedChange::MotionCandidate) => {
                return matches!(panel, Properties | FunctionEditor);
            }
            Some(ScopedChange::AnimationFrame {
                parameters,
                timeline,
                inspector,
                expressions,
            }) => {
                return match panel {
                    DrawOrder | AnimationPose => true,
                    Parameters => parameters,
                    AnimationExpressions => expressions,
                    FunctionEditor => timeline,
                    Properties => inspector,
                    _ => false,
                };
            }
            None => {}
        }
        if self.revealed.contains(panel)
            || [Document, Selection, Structure, Workspace, Modal, Settings]
                .into_iter()
                .any(|change| self.includes(change))
        {
            return true;
        }
        if self.includes(ParameterRows) && panel == Parameters {
            return true;
        }
        if self.includes(ObjectNames) && !panel.is_viewport() {
            return true;
        }
        if self.includes(ExpressionPreview) && panel == AnimationExpressions {
            return true;
        }
        if self.includes(TreeState)
            && matches!(
                panel,
                PartsTree
                    | Deformers
                    | BoneTree
                    | Constraints
                    | DrawOrder
                    | Properties
                    | FunctionEditor
                    | Parameters
            )
        {
            return true;
        }
        if self.includes(MotionChannels)
            && matches!(
                panel,
                Assets
                    | AnimationMotions
                    | FunctionEditor
                    | AnimationExpressions
                    | AnimationPhysics
                    | AnimationPose
                    | Pose
                    | Relations
                    | Properties
                    | Parameters
                    | DrawOrder
            )
        {
            return true;
        }
        match panel {
            PartsTree | Deformers | BoneTree | Skins | Constraints | Relations | BlendShapes
            | Glue | Pose | Resources | Assets | AnimationMotions | AnimationExpressions
            | AnimationPhysics => self.includes(PropertyValues),
            Properties | DrawOrder | Parameters | Keyforms | FunctionEditor | AnimationPose
            | ModelingViewport | AnimationViewport => {
                self.includes(PropertyValues)
                    || self.includes(PosePreview)
                    || self.includes(Appearance)
            }
        }
    }

    pub(crate) fn observe<T: 'static>(
        owner: &WeakEntity<EditorView>,
        kind: PanelKind,
        cx: &mut Context<T>,
    ) -> Subscription {
        let panel = cx.weak_entity();
        App::subscribe(cx, &owner.upgrade().unwrap(), move |_, event: &Self, cx| {
            if event.refreshes(kind)
                && let Some(panel) = panel.upgrade()
            {
                cx.notify(panel.entity_id());
            }
        })
    }

    pub(crate) fn observe_in<T: 'static>(
        owner: &WeakEntity<EditorView>,
        kind: PanelKind,
        window: &Window,
        sync: fn(&mut T, &mut Window, &mut Context<T>),
        cx: &mut Context<T>,
    ) -> Subscription {
        let panel = cx.weak_entity();
        let window = window.window_handle();
        App::subscribe(cx, &owner.upgrade().unwrap(), move |_, event: &Self, cx| {
            let close_timeline = kind == PanelKind::FunctionEditor && event.hidden.contains(kind);
            if !event.refreshes(kind) && !close_timeline {
                return;
            }
            if event.scoped.is_some() {
                if let Some(panel) = panel.upgrade() {
                    cx.notify(panel.entity_id());
                }
            } else {
                let _ = window.update(cx, |_, window, cx| {
                    let _ = panel.update(cx, |panel, cx| sync(panel, window, cx));
                });
            }
        })
    }
}

impl EditorView {
    pub(super) fn sync_expression_preview(&mut self) -> bool {
        let animation = self.editor.animation();
        let enabled = animation.is_some_and(|a| a.preview_effects().expressions);
        let selected = animation.and_then(|a| a.preview_expression());
        let active = self
            .displayed_animation()
            .map_or(&[][..], |frame| frame.active_expressions.as_slice());
        let previous = &self.invalidations.expression_preview;
        if (previous.0, previous.1.as_deref(), previous.2.as_slice()) == (enabled, selected, active)
        {
            return false;
        }
        self.invalidations.expression_preview =
            (enabled, selected.map(str::to_owned), active.to_vec());
        true
    }

    pub(super) fn publish_invalidation(
        &mut self,
        visible: bool,
        modal: bool,
        cx: &mut Context<Self>,
    ) {
        let expressions_changed = self.sync_expression_preview();
        let document = self.editor.document();
        let effect = document
            .map(|doc| doc.take_document_effect())
            .unwrap_or_default();
        let next = Revisions {
            document: self.editor.active_id(),
            editing: self.editor.editing_context_token(),
            workspace: self.editor.workspace_revision(),
            model: document.map(|doc| doc.model_generation()),
            tree: self.editor.tree_revision(),
            tree_editable: self.editor.can_edit_tree_state(),
            properties: document.map(|doc| doc.properties_revision()),
            pose: document.map(|doc| doc.preview_revision()),
            inspection: self.editor.inspection_context_token(),
            motion: self.editor.animation().map(|animation| {
                (
                    animation.preview_generation,
                    animation.edit_time.to_bits(),
                    animation.playback_speed.to_bits(),
                    animation.playing,
                )
            }),
            modal,
            locale: rust_i18n::locale().to_string(),
            theme: crate::theme::current(cx),
            scale: crate::ui::compact::scale(cx).to_bits(),
        };
        let context = document.map(|doc| doc.context());
        let displayed = PanelSet::displayed(self.dock.as_ref(), visible, cx);
        let state = &mut self.invalidations;
        let mut event = EditorInvalidation {
            changes: 0,
            revealed: PanelSet(displayed.0 & !state.displayed.0),
            hidden: PanelSet(state.displayed.0 & !displayed.0),
            displayed,
            scoped: None,
        };
        state.displayed = displayed;
        if expressions_changed {
            event.insert(Change::ExpressionPreview);
        }
        use zipzi_editor_core::DocumentChange as ModelChange;
        for (model, panel) in [
            (ModelChange::Structure, Change::Structure),
            (ModelChange::Names, Change::ObjectNames),
            (ModelChange::Locks, Change::TreeState),
            (ModelChange::Visibility, Change::TreeState),
            (ModelChange::DisplayColor, Change::PropertyValues),
            (ModelChange::Appearance, Change::Appearance),
            (ModelChange::Pose, Change::PosePreview),
            (ModelChange::MotionChannels, Change::MotionChannels),
            (ModelChange::Full, Change::Document),
        ] {
            if effect.contains(model) {
                event.insert(panel);
            }
        }
        if let Some(previous) = &state.revisions {
            for (changed, change) in [
                (previous.document != next.document, Change::Document),
                (
                    previous.tree_editable != next.tree_editable,
                    Change::TreeState,
                ),
                (
                    previous.editing != next.editing || previous.workspace != next.workspace,
                    Change::Workspace,
                ),
                (
                    effect.is_empty()
                        && (previous.model != next.model || previous.tree != next.tree),
                    Change::Structure,
                ),
                (
                    effect.is_empty() && previous.properties != next.properties,
                    Change::PropertyValues,
                ),
                (previous.inspection != next.inspection, Change::Selection),
                (
                    previous.pose != next.pose || previous.motion != next.motion,
                    Change::PosePreview,
                ),
                (previous.modal != next.modal, Change::Modal),
                (
                    previous.locale != next.locale
                        || previous.theme != next.theme
                        || previous.scale != next.scale,
                    Change::Settings,
                ),
            ] {
                if changed {
                    event.insert(change);
                }
            }
        } else {
            event.insert(Change::Document);
        }

        let selection = self.editor.workspace_selection();
        let inspected = context.and_then(|context| context.inspected.as_ref());
        let focus = context.and_then(|context| context.parameter_focus.as_ref());
        let binding = context.and_then(|context| context.active_binding.as_ref());
        if state.selection != selection
            || state.inspected.as_ref() != inspected
            || state.focus.as_ref() != focus
            || state.binding.as_ref() != binding
        {
            state.selection = selection.to_vec();
            state.inspected = inspected.cloned();
            state.focus = focus.cloned();
            state.binding = binding.cloned();
            event.insert(Change::Selection);
        }
        let (rows, search) = self.editor.parameter_row_scope();
        if state.parameter_rows != rows || state.parameter_search != search {
            state.parameter_rows.clear();
            state.parameter_rows.extend_from_slice(rows);
            state.parameter_search.clear();
            state.parameter_search.push_str(search);
            event.insert(Change::ParameterRows);
        }
        state.revisions = Some(next);
        if event.changes != 0
            || event.revealed != PanelSet::default()
            || event.hidden.contains(PanelKind::FunctionEditor)
        {
            cx.emit(event);
        }
    }

    pub(crate) fn invalidate_panels(&self, change: ScopedChange, cx: &mut Context<Self>) {
        cx.emit(EditorInvalidation {
            changes: 0,
            revealed: PanelSet::default(),
            hidden: PanelSet::default(),
            displayed: self.invalidations.displayed,
            scoped: Some(change),
        });
    }
}
