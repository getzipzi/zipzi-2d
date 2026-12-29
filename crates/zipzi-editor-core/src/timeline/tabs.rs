//! Per-document navigation. The clip cache owns channel selection, zoom and
//! curve settings. A tab keeps only the input and the route to the definition.
use zipzi_core::function::PropertyKey as StateProperty;
mod definition;
mod sources;
use super::calls::{ControlOrigin, Parent};
use crate::{
    AnimationPreviewMode, AnimationSelection, DocumentId, EditingContext, Editor, MotionSelection,
};
use anyhow::{Result, anyhow, ensure};
pub use definition::DefinitionView;
pub use sources::SourceRoute;
use zipzi_core::function::{Arguments, CHARACTER_INSTANCE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditTarget {
    Setup,
    SetupPreview,
    SetupWeights,
    ChooseFunction,
    Motion,
    Character,
    Expression,
    Definition,
    Result,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionTab {
    pub target: EditTarget,
    pub previous: bool,
    pub definition: String,
    pub name: String,
    pub active: bool,
    pub valid: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TargetMode {
    Setup,
    SetupPreview,
    SetupWeights,
    #[default]
    Function,
}

pub(crate) struct SetupEffects(pub(crate) Vec<crate::SetupPreviewEffect>);

impl Default for SetupEffects {
    fn default() -> Self {
        use crate::SetupPreviewEffect::*;
        Self(vec![Mouse, Blink, Breath, Physics])
    }
}

#[derive(Default)]
pub(crate) struct FunctionTabs {
    source_path: Vec<sources::ReturnPoint>,
    pub(crate) generation: u64,
    entries: Vec<Tab>,
    recent: Vec<String>,
    pub(crate) mode: TargetMode,
    setup_values: Arguments,
    pub(crate) setup_effects: SetupEffects,
    character_values: Arguments,
    pub(super) parameter_rows: std::collections::HashMap<String, super::ParameterRowSelection>,
    pub(crate) preview_cursor: Option<f32>,
}

#[derive(Clone)]
struct Tab {
    definition: String,
    name: String,
    show_parent: bool,
    source: Source,
}

#[derive(Clone)]
enum Source {
    Motion {
        motion: MotionSelection,
        cursor: f32,
        selection: AnimationSelection,
        parents: Vec<Parent>,
        origin: Option<ControlOrigin>,
        sample: Option<f32>,
    },
    Character(String),
    Expression(String),
    Definition(DefinitionView),
}

impl Tab {
    fn label(&self, doc: &crate::Document) -> String {
        let model = doc.model();
        match &self.source {
            Source::Motion { motion, .. } => {
                model.motion_source(&motion.clip_id).map(|m| m.name.clone())
            }
            Source::Expression(id) => model.expression(id).map(|e| e.name.clone()),
            Source::Character(axis) => model.parameter(axis).map(|p| p.name.clone()),
            Source::Definition(_) => model
                .function_catalog()
                .get(&self.definition)
                .map(|t| t.name.clone()),
        }
        .unwrap_or_else(|| self.name.clone())
    }

    fn valid(&self, doc: &crate::Document) -> bool {
        let model = doc.model();
        match &self.source {
            Source::Expression(id) => model.expression(id).is_some(),
            Source::Character(axis) => model.parameter(axis).is_some(),
            Source::Definition(view) => view.valid(&model),
            Source::Motion {
                motion,
                parents,
                origin,
                ..
            } => {
                model
                    .motion_source(&motion.clip_id)
                    .is_some_and(|m| m.function_id == self.definition)
                    && doc
                        .animation_catalog()
                        .motions
                        .iter()
                        .any(|m| m.selection == *motion && m.playable())
                    && super::calls::valid_path(&model, &motion.clip_id, parents, origin.as_ref())
            }
        }
    }
}

impl FunctionTabs {
    pub(crate) fn showing_parent(&self) -> bool {
        self.current().is_some_and(|t| t.show_parent)
    }

    pub(crate) fn toggle_parent(&mut self) {
        if let Some(t) = self.current_mut() {
            t.show_parent = !t.show_parent;
        }
    }

    fn current(&self) -> Option<&Tab> {
        let key = self.recent.last()?;
        self.entries.iter().find(|t| &t.definition == key)
    }
    fn current_mut(&mut self) -> Option<&mut Tab> {
        let key = self.recent.last()?;
        self.entries.iter_mut().find(|t| &t.definition == key)
    }

    pub(crate) fn activate_character(&mut self, axis: &str, name: &str) {
        self.activate(Tab {
            // Each axis has its own tab but edits the same character instance.
            definition: format!("parameter/{axis}"),
            name: name.to_owned(),
            show_parent: false,
            source: Source::Character(axis.into()),
        });
    }

    fn activate(&mut self, tab: Tab) {
        self.mode = TargetMode::Function;
        self.preview_cursor = None;
        self.recent.retain(|id| id != &tab.definition);
        self.recent.push(tab.definition.clone());
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|t| t.definition == tab.definition)
        {
            *existing = tab;
        } else {
            self.entries.push(tab);
        }
    }
}

impl crate::Document {
    /// Initialize the target and evaluator together before publishing the first viewport.
    pub(crate) fn start_editing(&mut self, context: EditingContext) {
        self.tabs.mode = match context {
            EditingContext::Modeling => TargetMode::Setup,
            EditingContext::Animation => TargetMode::Function,
        };
        self.tabs.setup_values = self
            .session
            .preview_values()
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        self.session.preview.set_setup(self.in_setup());
    }

    fn restore_tab_values(&mut self, values: &Arguments) -> Result<()> {
        let restored: Vec<_> = {
            let model = self.model();
            model
                .parameter_order()
                .iter()
                .filter_map(|id| {
                    let p = model.parameter(id)?;
                    let value = values.get(id).copied().unwrap_or(p.default_value);
                    Some((id.clone(), value.clamp(p.minimum, p.maximum)))
                })
                .collect()
        };
        self.set_preview_parameters(&restored)
    }

    pub(crate) fn in_setup(&self) -> bool {
        self.tabs.mode == TargetMode::Setup
    }

    pub(crate) fn character_axis_active(&self) -> bool {
        self.tabs.mode == TargetMode::Function
            && self
                .tabs
                .current()
                .is_some_and(|t| matches!(t.source, Source::Character(_)) && t.valid(self))
    }
}

impl Editor {
    pub fn edit_target(&self) -> EditTarget {
        use EditTarget::*;
        let Some(s) = self.active_session() else {
            return Unavailable;
        };

        let a = &s.animation;
        let tabs = &s.document.tabs;
        match tabs.mode {
            TargetMode::Setup => return Setup,
            TargetMode::SetupPreview => return SetupPreview,
            TargetMode::SetupWeights => {
                let pinned = tabs.current().is_some_and(|tab| {
                    tab.valid(s.document()) && matches!(&tab.source, Source::Motion { motion, .. } if a.playback.motion.as_ref() == Some(motion))
                });
                return if pinned { SetupWeights } else { Unavailable };
            }
            TargetMode::Function => {}
        }
        let Some(tab) = tabs.current() else {
            return ChooseFunction;
        };
        if !tab.valid(s.document()) {
            return Unavailable;
        }
        match &tab.source {
            Source::Expression(_) => Expression,
            Source::Character(_) => Character,
            Source::Definition(_) => Definition,
            Source::Motion { .. } if self.previewing_caller() => Result,
            Source::Motion { motion, .. } if a.playback.motion.as_ref() != Some(motion) => {
                Unavailable
            }
            Source::Motion { .. } if a.playback.preview_mode == AnimationPreviewMode::Result => {
                Result
            }
            Source::Motion { .. } => Motion,
        }
    }

    /// A property address must be valid for the current destination both when
    /// starting a live preview and when committing an inspector text edit.
    pub fn property_write_allowed(
        &self,
        object: &crate::ObjectRef,
        scope: &crate::PropertyScope,
    ) -> bool {
        use crate::ObjectKind as K;
        if self.read_only_preview() {
            return false;
        }
        if object.kind == K::MotionGroup {
            return matches!(
                self.edit_target(),
                EditTarget::Motion | EditTarget::ChooseFunction
            );
        }
        if matches!(object.kind, K::Motion | K::MotionRegistration) {
            return self.motion_head_editable()
                && self
                    .animation()
                    .and_then(|a| a.motion.as_ref())
                    .is_some_and(|m| match object.kind {
                        K::Motion => m.clip_id == object.id,
                        K::MotionRegistration => m.entry.as_deref() == Some(object.id.as_str()),
                        _ => false,
                    });
        }
        if matches!(object.kind, K::Expression | K::ExpressionEntry) {
            let current = self
                .expression_target()
                .or_else(|| self.animation().and_then(|a| a.expression.as_deref()));
            return matches!(
                self.edit_target(),
                EditTarget::Motion | EditTarget::ChooseFunction | EditTarget::Expression
            ) && self.animation().is_some_and(|a| !a.playing)
                && current.is_some_and(|id| match object.kind {
                    K::Expression => id == object.id,
                    K::ExpressionEntry => self.document().is_some_and(|d| {
                        d.model()
                            .expression_entry(&object.id)
                            .is_some_and(|(e, _)| e.id == id)
                    }),
                    _ => false,
                });
        }
        self.property_target_writable(scope)
    }

    pub(crate) fn property_target_writable(&self, scope: &crate::PropertyScope) -> bool {
        use crate::PropertyScope as S;
        if self.read_only_preview()
            || (self.edit_target() == EditTarget::Character
                && self.document().is_some_and(|d| d.linked_preview()))
        {
            return false;
        }

        match self.edit_target() {
            EditTarget::Setup => matches!(scope, S::Object | S::Resource { .. }),
            EditTarget::Character => matches!(
                scope,
                S::MeshCell { .. }
                    | S::DeformerKeyform { .. }
                    | S::Shape { .. }
                    | S::OffscreenKeyform { .. }
                    | S::GlueKeyform { .. }
                    | S::GlueBlendShape { .. }
            ),
            _ => false,
        }
    }

    pub fn active_parameter_axis(&self) -> Option<&str> {
        if self.edit_target() != EditTarget::Character {
            return None;
        }
        match &self.active_session()?.document.tabs.current()?.source {
            Source::Character(axis) => Some(axis),
            _ => None,
        }
    }

    /// Read-only previews allow time navigation and selection, never authoring.
    pub fn read_only_preview(&self) -> bool {
        match self.edit_target() {
            EditTarget::Result | EditTarget::SetupPreview => true,
            EditTarget::Motion => self
                .active_session()
                .is_some_and(|s| s.document.tabs.showing_parent()),
            _ => false,
        }
    }

    pub(crate) fn motion_target_writable(&self) -> bool {
        self.edit_target() == EditTarget::Motion && !self.read_only_preview()
    }

    pub fn active_asset(&self) -> Option<crate::AssetKey> {
        let tabs = &self.active_session()?.document.tabs;
        if tabs.mode != TargetMode::Function {
            return None;
        }
        match &tabs.current()?.source {
            Source::Motion { motion, .. } => Some(crate::AssetKey::Motion(motion.clone())),
            Source::Definition(view) => Some(crate::AssetKey::Definition(view.definition.clone())),
            Source::Expression(id) => Some(crate::AssetKey::Expression(id.clone())),
            Source::Character(_) => None,
        }
    }

    pub fn function_tabs(&self) -> Vec<FunctionTab> {
        let Some(s) = self.active_session() else {
            return vec![];
        };
        let tabs = &s.document.tabs;
        tabs.entries
            .iter()
            .map(|t| FunctionTab {
                definition: t.definition.clone(),
                name: match &t.source {
                    Source::Character(axis) => s
                        .document
                        .model()
                        .parameter(axis)
                        .map_or_else(|| t.name.clone(), |p| p.name.clone()),
                    _ => t.label(s.document()),
                },
                target: match &t.source {
                    Source::Motion { .. } => EditTarget::Motion,
                    Source::Expression(_) => EditTarget::Expression,
                    Source::Character(_) => EditTarget::Character,
                    Source::Definition(_) => EditTarget::Definition,
                },
                previous: tabs.recent.iter().rev().nth(1) == Some(&t.definition),
                active: tabs.mode == TargetMode::Function
                    && tabs.recent.last() == Some(&t.definition),
                valid: t.valid(s.document()),
            })
            .collect()
    }

    pub(crate) fn previewing_caller(&self) -> bool {
        let Some(s) = self.active_session() else {
            return false;
        };
        let animation = &s.animation.playback;
        animation.preview_mode == AnimationPreviewMode::Result
            && matches!(s.document.tabs.current().map(|t| &t.source),
                Some(Source::Motion { parents, .. }) if parents.first().is_some_and(|p| Some(&p.motion) == animation.motion.as_ref()))
    }

    pub fn character_input_cursor(&self) -> Option<f32> {
        let doc = self.document()?;
        let Source::Character(axis) = &doc.tabs.current()?.source else {
            return None;
        };
        let model = doc.model();
        Some(doc.parameter_edit_input(model.parameter(axis)?))
    }

    pub fn current_function_name(&self) -> Option<String> {
        let s = self.active_session()?;
        let tab = s.document.tabs.current()?;
        if matches!(tab.source, Source::Motion { .. })
            && let Some(motion) = &s.animation.playback.motion
        {
            return Some(
                s.document
                    .model()
                    .motion_source(&motion.clip_id)?
                    .name
                    .clone(),
            );
        }
        Some(tab.label(s.document()))
    }

    pub(crate) fn remember_cursor(&mut self) {
        let Some(s) = self.active_session_mut() else {
            return;
        };
        let a = &mut s.animation;
        // The saved Setup inputs belong to the base pose, never the audition.
        if s.document.tabs.mode == TargetMode::SetupPreview {
            return;
        }
        if s.document.tabs.mode == TargetMode::Setup {
            s.document.tabs.setup_values = s
                .document
                .session
                .preview_values()
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect();
            return;
        }
        if s.document.character_axis_active() {
            s.document.tabs.character_values = s
                .document
                .session
                .preview_values()
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect();
            return;
        }
        let tabs = &mut s.document.tabs;
        let Some(id) = tabs.recent.last() else { return };
        let Some(tab) = tabs.entries.iter_mut().find(|t| t.definition == *id) else {
            return;
        };
        if let Source::Motion {
            motion,
            cursor,
            selection,
            ..
        } = &mut tab.source
            && a.playback.motion.as_ref() == Some(motion)
        {
            *cursor = tabs.preview_cursor.unwrap_or(a.playback.edit_time);
            *selection = a.playback.selection.clone();
        }
    }

    /// Only explicit panel changes start an audition. Capture the baseline once,
    /// before applying the first input. Tab restoration and Reset stay in their mode.
    pub(crate) fn preview_panel_input(
        &mut self,
        apply: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        if !self.document().is_some_and(|doc| doc.in_setup()) {
            return apply(self);
        }
        self.remember_cursor();
        let before = self.document().unwrap().preview_revision();
        apply(self)?;
        if self.document().unwrap().preview_revision() != before {
            self.activate_setup_preview(true)?;
        }
        Ok(())
    }

    pub fn enter_setup(&mut self, doc: DocumentId) -> Result<()> {
        self.change_function_target(doc, EditingContext::Modeling)?;
        self.remember_cursor();
        let s = self.active_session_mut().unwrap();
        s.document
            .restore_tab_values(&s.document.tabs.setup_values.clone())?;
        s.document.tabs.mode = TargetMode::Setup;
        s.document.session.preview.set_setup(true);
        s.invalidate_scene();
        Ok(())
    }

    pub fn enter_setup_weights(&mut self, doc: DocumentId) -> Result<()> {
        ensure!(
            self.motion_head_editable(),
            "Pause on an editable motion first"
        );
        self.change_function_target(doc, EditingContext::Animation)?;
        self.remember_cursor();
        let tabs = &mut self.active_session_mut().unwrap().document.tabs;
        tabs.mode = TargetMode::SetupWeights;
        Ok(())
    }

    pub fn resume_function(&mut self, doc: DocumentId) -> Result<()> {
        // Setup leaves the paused motion and its absolute result clock in place.
        // Re-loading that same clip would restart playback and expression fades.
        if matches!(self.edit_target(), EditTarget::Setup | EditTarget::SetupPreview) && self.active_session().is_some_and(|s| {
            s.document.tabs.current().is_some_and(|t| t.valid(s.document()) &&
                matches!(&t.source, Source::Motion { motion, .. } if Some(motion) == s.animation.playback.motion.as_ref()))
        }) {
            self.change_function_target(doc, EditingContext::Animation)?;
            self.remember_cursor();
            self.active_session_mut().unwrap().document.tabs.mode = TargetMode::Function;
            return Ok(());
        }
        if let Some(id) = self
            .active_session()
            .and_then(|s| s.document.tabs.recent.last())
            .cloned()
        {
            return self.activate_function_tab(doc, &id);
        }
        self.change_function_target(doc, EditingContext::Animation)?;
        self.remember_cursor();
        self.active_session_mut().unwrap().document.tabs.mode = TargetMode::Function;
        self.clear_active_motion();
        Ok(())
    }

    pub fn expression_target(&self) -> Option<&str> {
        let s = self.active_session()?;
        let tabs = &s.document.tabs;
        let Source::Expression(id) = &tabs.current()?.source else {
            return None;
        };
        (tabs.mode == TargetMode::Function && s.document.model().expression(id).is_some())
            .then_some(id)
    }

    /// Selecting a preview expression still controls the animation schedule.
    /// Opening the asset only changes the editing target and inspection.
    pub fn open_expression(&mut self, doc: DocumentId, id: &str) -> Result<()> {
        ensure!(self.active_id() == Some(doc), "Document changed");
        let name = self
            .document()
            .and_then(|d| d.model().expression(id).map(|e| e.name.clone()))
            .ok_or_else(|| anyhow!("Expression removed"))?;
        self.change_function_target(doc, EditingContext::Animation)?;
        self.remember_cursor();
        self.pause_animation();
        let s = self.active_session_mut().unwrap();
        s.document.tabs.activate(Tab {
            definition: format!("expression/{id}"),
            name,
            show_parent: false,
            source: Source::Expression(id.into()),
        });
        let a = &mut s.animation.playback;
        a.selection.inspected_field = None;
        a.selection.inspected = Some(crate::ObjectRef::new(crate::ObjectKind::Expression, id));
        a.rebuild();
        s.animation.timeline.binding_generation += 1;
        Ok(())
    }

    pub fn follow_character_axis(&mut self, doc: DocumentId, axis: &str) -> Result<()> {
        self.follow_source(|this| this.open_character_axis(doc, axis))
    }

    pub fn open_character_axis(&mut self, doc: DocumentId, axis: &str) -> Result<()> {
        self.show_character_axis(doc, axis, true)
    }

    fn show_character_axis(
        &mut self,
        doc: DocumentId,
        axis: &str,
        follow_motion: bool,
    ) -> Result<()> {
        ensure!(self.active_id() == Some(doc), "Document changed");
        let name = self
            .document()
            .and_then(|d| d.model().parameter(axis).map(|p| p.name.clone()))
            .ok_or_else(|| anyhow!("Unknown parameter"))?;
        // Transfer the authored inputs, never the linked control results.
        let inputs: Vec<_> = if follow_motion && self.edit_target() == EditTarget::Motion {
            let model = self.document().unwrap().model();
            model
                .parameter_order()
                .iter()
                .filter_map(|id| {
                    let channel = super::TimelineChannelId::Property(StateProperty::Parameter {
                        parameter: id.clone(),
                    });
                    let parameter = model.parameter(id)?;
                    let value = self
                        .motion_field_value(&channel)
                        .unwrap_or(parameter.default_value);
                    Some((
                        id.clone(),
                        value.clamp(parameter.minimum, parameter.maximum),
                    ))
                })
                .collect()
        } else {
            Vec::new()
        };
        self.change_function_target(doc, EditingContext::Modeling)?;
        self.remember_cursor();
        let s = self.active_session_mut().unwrap();
        if !follow_motion {
            s.document
                .restore_tab_values(&s.document.tabs.character_values.clone())?;
        } else if !inputs.is_empty() {
            s.document.set_preview_parameters(&inputs)?;
        }
        s.document.open_parameter_timeline(axis)?;
        s.document.tabs.activate_character(axis, &name);
        if !follow_motion {
            s.document.restore_parameter_rows(axis)?;
        }
        s.invalidate_scene();
        Ok(())
    }

    pub(crate) fn prepare_motion_tab(
        &mut self,
        doc: DocumentId,
        motion: &MotionSelection,
    ) -> Result<()> {
        let tab = {
            let model = self.document().unwrap().model();
            let source = model
                .motion_source(&motion.clip_id)
                .ok_or_else(|| anyhow!("Missing motion definition"))?;
            Tab {
                definition: source.function_id.clone(),
                name: source.name.clone(),
                show_parent: false,
                source: Source::Motion {
                    motion: motion.clone(),
                    cursor: 0.,
                    selection: Default::default(),
                    parents: vec![],
                    origin: None,
                    sample: None,
                },
            }
        };
        self.change_function_target(doc, EditingContext::Animation)?;
        self.remember_cursor();
        self.apply_animation_preview_mode(AnimationPreviewMode::Editing)?;
        self.active_session_mut()
            .unwrap()
            .document
            .tabs
            .activate(tab);
        Ok(())
    }

    pub(super) fn record_call_tab(&mut self, sample_time: f32, first: bool) {
        let session = self.active_session_mut().unwrap();
        let t = &mut session.animation.timeline;
        if first && let Some(clip) = t.current_mut() {
            clip.view.snap = false;
        }
        let Some(tab) = session.document.tabs.current_mut() else {
            return;
        };
        if let Source::Motion {
            parents,
            origin,
            sample,
            ..
        } = &mut tab.source
        {
            parents.clone_from(&t.parents);
            origin.clone_from(&t.origin);
            *sample = Some(sample_time);
        }
    }

    /// K fills the selected visible channels in one draft. The diamond button
    /// remains a separate toggle. Resolve the full selection before writing.
    pub fn key_function_selection(&mut self, doc: DocumentId) -> Result<()> {
        if self.edit_target() == EditTarget::Character && self.focused_function_curve().is_none() {
            let view = self
                .document()
                .and_then(crate::Document::parameter_timeline)
                .ok_or_else(|| anyhow!("Missing parameter axis"))?;
            return self.key_parameter_rows(doc, view.source());
        }
        if matches!(
            self.edit_target(),
            EditTarget::Character | EditTarget::Definition
        ) {
            return self.key_local_curve(doc);
        }
        ensure!(
            self.active_id() == Some(doc) && self.edit_target() == EditTarget::Motion,
            "Choose an editable motion"
        );
        let view = self
            .timeline_view()
            .ok_or_else(|| anyhow!("Select a function"))?;
        let rows = self
            .timeline_visible_rows()
            .ok_or_else(|| anyhow!("Select a channel"))?;
        let mut writes = Vec::new();
        let mut selected = false;
        let mut seen = std::collections::HashSet::new();
        for row in rows.iter().filter(|row| view.channels.contains(&row.id)) {
            let Some(channel) = &row.channel else {
                continue;
            };
            selected = true;
            if self.motion_field_key_at_head_for_track(channel, row.track_id.as_deref())
                == Some(true)
            {
                continue;
            }
            let write =
                self.motion_field_command_for_track(channel, row.track_id.as_deref(), None)?;
            let source = match &write {
                super::TimelineCommand::InsertKey { track_id, .. } => track_id.clone(),
                _ => row.track_id.clone(),
            };
            if seen.insert((channel.clone(), source)) {
                writes.push(write);
            }
        }
        ensure!(selected, "Select a writable channel");
        if writes.is_empty() {
            return Ok(());
        }
        self.execute_timeline(doc, super::TimelineCommand::WriteSelection(writes))
    }

    pub fn function_sample_time(&self) -> Option<f32> {
        match &self.active_session()?.document.tabs.current()?.source {
            Source::Motion { sample, .. } => *sample,
            _ => None,
        }
    }

    pub fn activate_function_tab(&mut self, doc: DocumentId, definition: &str) -> Result<()> {
        ensure!(self.active_id() == Some(doc), "Document changed");
        self.remember_cursor();
        let s = self
            .active_session()
            .ok_or_else(|| anyhow!("Document unavailable"))?;
        let tab = s
            .document
            .tabs
            .entries
            .iter()
            .find(|t| t.definition == definition)
            .filter(|t| t.valid(s.document()))
            .cloned()
            .ok_or_else(|| anyhow!("Function or call path unavailable"))?;
        match tab.source {
            Source::Expression(id) => self.open_expression(doc, &id),
            Source::Definition(_) => self.show_definition(doc, tab),
            Source::Character(axis) => self.show_character_axis(doc, &axis, false),
            Source::Motion {
                motion,
                cursor,
                selection,
                parents,
                origin,
                sample,
            } => {
                self.select_motion(doc, motion)?;
                self.seek_timeline(doc, cursor)?;
                let s = self.active_session_mut().unwrap();
                s.animation.playback.selection = selection;
                let t = &mut s.animation.timeline;
                t.parents = parents;
                t.origin = origin;
                t.sync_path(&s.document.model());
                if let Some(time) = sample {
                    self.record_call_tab(time, false);
                    if tab.show_parent {
                        self.active_session_mut()
                            .unwrap()
                            .document
                            .tabs
                            .toggle_parent();
                    }
                }
                Ok(())
            }
        }
    }

    pub fn close_function_tab(&mut self, doc: DocumentId, definition: &str) -> Result<()> {
        ensure!(self.active_id() == Some(doc), "Document changed");
        let s = self
            .active_session()
            .ok_or_else(|| anyhow!("Document unavailable"))?;
        let tabs = &s.document.tabs;
        let tab = tabs
            .entries
            .iter()
            .find(|t| t.definition == definition)
            .ok_or_else(|| anyhow!("Tab closed"))?;
        let clip = match &tab.source {
            Source::Motion { motion, .. } => Some(motion.clip_id.clone()),
            _ => None,
        };
        if tabs.recent.last().is_some_and(|id| id == definition)
            && tabs.mode == TargetMode::Function
        {
            let next = tabs
                .recent
                .iter()
                .rev()
                .skip(1)
                .find(|id| {
                    tabs.entries
                        .iter()
                        .any(|t| &t.definition == *id && t.valid(s.document()))
                })
                .cloned();
            if let Some(next) = next {
                self.activate_function_tab(doc, &next)?;
            } else {
                self.change_function_target(doc, EditingContext::Animation)?;
                self.clear_active_motion();
                self.active_session_mut()
                    .unwrap()
                    .document
                    .tabs
                    .recent
                    .clear();
            }
        }
        let session = self.active_session_mut().unwrap();
        let t = &mut session.animation.timeline;
        session
            .document
            .tabs
            .entries
            .retain(|t| t.definition != definition);
        session.document.tabs.recent.retain(|id| id != definition);
        if let Some(axis) = definition.strip_prefix("parameter/") {
            session.document.tabs.parameter_rows.remove(axis);
        }
        session
            .document
            .tabs
            .source_path
            .retain(|point| !point.references(definition));
        if let Some(clip) = clip
            && t.active.as_ref() != Some(&clip)
        {
            t.clips.remove(&clip);
        }
        Ok(())
    }
}
