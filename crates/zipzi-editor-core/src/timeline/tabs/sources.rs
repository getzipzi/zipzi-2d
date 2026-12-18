//! Read-only result inspection and explicit transitions to a source editor.
use super::*;
use crate::{
    ExpressionTrigger, FunctionContribution, ObjectKind as K, ObjectRef, TimelineChannelId,
    TimelineRowId, TimelineViewState,
};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::function::{FunctionSource, SourceKind as S};
use zipzi_core::state::{ContentId, DocumentState};

#[derive(Debug, Clone, PartialEq)]
pub struct SourceRoute {
    pub source: FunctionSource,
    pub open_node: bool,
    pub request: Option<u64>,
    pub participation: Option<zipzi_animation::Participation>,
    pub overridden_by: Option<String>,
    pub solver_position: Option<usize>,
    pub solver_inputs: Vec<(String, Option<f32>)>,
    pub activation: Option<usize>,
    pub elapsed: Option<f32>,
    pub substep: Option<u32>,
    pub value: Option<f32>,
    pub discrete: Option<zipzi_core::skeleton::DiscreteWrite>,
    pub input: Option<String>,
    content: ContentId,
    document: DocumentId,
}

#[derive(Clone)]
pub(super) struct ReturnPoint {
    destination: Place,
    origin: SourceOrigin,
}

impl ReturnPoint {
    pub(super) fn references(&self, definition: &str) -> bool {
        self.origin.tab.definition == definition
            || self.destination.tab.as_deref() == Some(definition)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Place {
    mode: TargetMode,
    tab: Option<String>,
    path: Vec<String>,
}

impl FunctionTabs {
    fn place(&self) -> Place {
        let tab = self.current();
        let path = match tab.map(|t| &t.source) {
            Some(Source::Character(axis)) => vec![axis.clone()],
            Some(Source::Definition(view)) => view.path.clone(),
            Some(Source::Motion { parents, .. }) => {
                parents.iter().map(|p| p.call.clone()).collect()
            }
            _ => Vec::new(),
        };
        Place {
            mode: self.mode,
            tab: tab.map(|t| t.definition.clone()),
            path,
        }
    }
}

#[derive(Clone)]
struct SourceOrigin {
    tab: Tab,
    setup_object: Option<ObjectRef>,
    view: Option<TimelineViewState>,
    preview: AnimationPreviewMode,
    time: f32,
    local: f32,
    cursor: Option<f32>,
    expression: Option<String>,
    expressions: Vec<ExpressionTrigger>,
    selection: AnimationSelection,
    loop_position: bool,
}

fn label(model: &DocumentState, id: &str) -> String {
    model
        .parameter(id)
        .map(|p| p.name.clone())
        .or_else(|| model.bone(id).map(|b| b.name.clone()))
        .or_else(|| model.skeletal_constraint(id).map(|c| c.name.clone()))
        .or_else(|| model.mesh(id).map(|p| p.name.clone()))
        .or_else(|| model.part(id).map(|p| p.name.clone()))
        .or_else(|| model.motion_source(id).map(|m| m.name.clone()))
        .or_else(|| model.model_parameter_group(id).map(|g| g.name.clone()))
        .or_else(|| model.expression(id).map(|e| e.name.clone()))
        .or_else(|| {
            model
                .physics()
                .as_ref()?
                .data
                .settings
                .iter()
                .find(|g| g.id == id)
                .map(|g| g.external_id.clone())
        })
        .or_else(|| {
            model
                .pose()
                .as_ref()?
                .groups
                .iter()
                .find(|g| g.id == id)
                .map(|g| g.name.clone())
        })
        .unwrap_or_else(|| id.to_owned())
}

impl Editor {
    /// Cheap frame identity for invalidating an explicitly requested trace.
    /// Use the displayed recipe, even while the next seek is pending.
    pub fn function_trace_position(&self) -> Option<(u64, u64, f32)> {
        if self.edit_target() != EditTarget::Result {
            return None;
        }
        let (request, recipe, frame) = self.presented_recipe()?;
        let position = recipe.motion.as_ref().and_then(|m| {
            frame
                .motion_positions
                .iter()
                .find(|p| p.motion_id == m.clip_id)
        });
        Some((
            request,
            position.map_or(0, |p| p.loop_index),
            position.map_or(frame.time, |p| p.local_time),
        ))
    }
    pub(crate) fn upstream_contributions(
        &self,
        object: &ObjectRef,
    ) -> Result<Vec<FunctionContribution>> {
        let doc = self.active_id().ok_or_else(|| anyhow!("No document"))?;
        let mut rows = Vec::new();
        let current = self.document().unwrap().skeletal_document();
        let presented = if self.edit_target() == EditTarget::Result {
            Some(self.presented_function_trace(&object.id)?)
        } else {
            None
        };
        let model = if presented.is_some() {
            self.presented_recipe()
                .unwrap()
                .1
                .source
                .evaluation_snapshot()
                .document()
        } else {
            &current
        };
        let sources = match &presented {
            Some(shown) => &shown.trace.sources,
            None => &model.function_sources(&object.id)?,
        };
        let mut by_source = vec![vec![]; sources.len()];
        if let Some(shown) = &presented {
            for (idx, contribution) in shown.trace.contributions.iter().enumerate() {
                by_source[contribution.source].push((idx, contribution));
            }
        }
        let mut decisions = vec![None; sources.len()];
        if let Some(shown) = &presented {
            for decision in &shown.trace.constraint_decisions {
                let rig = if decision.simulation {
                    &shown.trace.simulation
                } else {
                    &shown.trace.rig
                };
                if let Some(rig) = rig {
                    let read = decision.read.and_then(|r| rig.reads.get(r));
                    let writer = decision
                        .replaced_by_slider
                        .and_then(|i| rig.writes.get(i))
                        .map(|w| w.application.as_str())
                        .or_else(|| decision.tracks.last().map(String::as_str));
                    decisions[decision.source] = Some((read, writer));
                }
            }
        }
        for (i, source) in sources.iter().enumerate() {
            if object.kind == K::PhysicsOutput
                && source.kind == S::PhysicsOutput
                && source.record == object.id
            {
                if let Some(node) = source.node.as_ref().and_then(|id| {
                    model
                        .physics()
                        .as_ref()?
                        .data
                        .settings
                        .iter()
                        .find(|g| g.id == source.owner)?
                        .node_index(id)
                }) {
                    rows.push(FunctionContribution {
                        call: source.owner.clone(),
                        source: label(model, &source.owner),
                        target: format!("#{}", node + 1),
                        before: None,
                        after: None,
                        weight: None,
                        input: None,
                        downstream: false,
                        route: Some(SourceRoute {
                            source: source.clone(),
                            open_node: true,
                            document: doc,
                            content: model.content_id(),
                            input: None,
                            request: presented.as_ref().map(|p| p.request),
                            participation: None,
                            overridden_by: None,
                            solver_position: None,
                            solver_inputs: vec![],
                            activation: None,
                            elapsed: None,
                            substep: None,
                            discrete: None,
                            value: None,
                        }),
                    });
                }
            }
            let mut add = |entry: Option<(usize, &zipzi_animation::Contribution)>, axis: usize| {
                let item = entry.map(|(_, c)| c);
                let discrete = entry
                    .and_then(|(idx, _)| presented.as_ref()?.trace.discrete.get(&idx))
                    .cloned();
                let first = source.inputs.get(axis);
                let input = match source.kind {
                    S::Control
                    | S::Shape
                    | S::ConstraintInput
                    | S::DrawOrder
                    | S::SlotColor
                    | S::Bone
                    | S::Sequence
                    | S::Attachment => first.cloned(),
                    _ => None,
                };
                let from = match source.kind {
                    S::Shape | S::PhysicsInput | S::PoseEntry | S::PoseLink => {
                        first.map_or_else(|| label(model, &source.owner), |id| label(model, id))
                    }
                    S::Control
                    | S::ConstraintInput
                    | S::DrawOrder
                    | S::SlotColor
                    | S::Bone
                    | S::Sequence
                    | S::Attachment => source
                        .path
                        .first()
                        .cloned()
                        .unwrap_or_else(|| source.record.clone()),
                    _ => label(model, &source.owner),
                };
                let step = presented
                    .as_ref()
                    .and_then(|p| p.trace.rig.as_ref())
                    .and_then(|t| {
                        t.function_steps.iter().find(|step| {
                            step.constraint == source.owner && source.kind == S::RigConstraint
                        })
                    });
                let route = SourceRoute {
                    input: input.clone(),
                    document: doc,
                    content: model.content_id(),
                    source: source.clone(),
                    open_node: false,
                    request: presented.as_ref().map(|p| p.request),
                    participation: presented.as_ref().map(|p| p.trace.participation[i]),
                    overridden_by: decisions[i].and_then(|(_, w)| w).map(|id| label(model, id)),
                    solver_position: step
                        .map(|s| s.position)
                        .or_else(|| decisions[i].and_then(|(read, _)| read.map(|r| r.position))),
                    solver_inputs: step
                        .into_iter()
                        .flat_map(|s| &s.inputs)
                        .map(|(key, value)| {
                            use zipzi_core::skeleton::{ConstraintKind, SolverSource};
                            let name =
                                match model.skeletal_constraint(&source.owner).map(|c| &c.kind) {
                                    Some(ConstraintKind::Function { inputs, .. }) => {
                                        match inputs.get(key) {
                                            Some(SolverSource::LocalRotation { bone }) => {
                                                format!("{} ↻", label(model, bone))
                                            }
                                            Some(SolverSource::Parameter { parameter }) => {
                                                label(model, parameter)
                                            }
                                            _ => key.clone(),
                                        }
                                    }
                                    _ => key.clone(),
                                };
                            (name, *value)
                        })
                        .collect(),
                    activation: item.and_then(|c| c.activation),
                    elapsed: item.and_then(|c| c.elapsed),
                    substep: item.and_then(|c| c.substep),
                    discrete,
                    value: item.and_then(|c| c.value),
                };
                rows.push(FunctionContribution {
                    call: source.path.first().cloned().unwrap_or_default(),
                    source: from,
                    target: source
                        .target
                        .as_deref()
                        .map(|id| label(model, id))
                        .unwrap_or_default(),
                    before: item.and_then(|v| v.before),
                    after: item.and_then(|v| v.after),
                    weight: item.and_then(|v| v.weight),
                    input,
                    downstream: false,
                    route: Some(route),
                });
            };
            if by_source[i].is_empty() {
                let count = if source.kind == S::Shape {
                    source.inputs.len().max(1)
                } else {
                    1
                };
                for j in 0..count {
                    add(None, j);
                }
            } else {
                for &(idx, item) in &by_source[i] {
                    add(Some((idx, item)), item.input.unwrap_or(0));
                }
            }
        }
        Ok(rows)
    }

    fn source_origin(&self) -> Option<SourceOrigin> {
        let s = self.active_session()?;
        let setup_object = match s.document.tabs.mode {
            TargetMode::Function => None,
            TargetMode::Setup if !s.document.tabs.source_path.is_empty() => {
                Some(self.active_inspection()?.object()?)
            }
            _ => return None,
        };
        let a = &s.animation.playback;
        let mut local = a.edit_time;
        let mut time = a.time;
        if self.edit_target() == EditTarget::Result
            && let Some((_, _, frame)) = self.presented_recipe()
        {
            time = frame.time;
            if let Some(motion) = &a.motion
                && let Some(pos) = frame
                    .motion_positions
                    .iter()
                    .find(|p| p.motion_id == motion.clip_id)
            {
                local = pos.local_time;
            }
        }
        Some(SourceOrigin {
            setup_object,
            tab: s.document.tabs.current()?.clone(),
            view: self.function_view_state().cloned(),
            preview: a.preview_mode,
            time,
            local,
            cursor: s.document.tabs.preview_cursor,
            expression: a.expression.clone(),
            expressions: a.expressions.clone(),
            selection: a.selection.clone(),
            loop_position: a.loop_position,
        })
    }

    /// Only explicit drill-down creates a return point. One operation can pass
    /// through intermediate tabs without adding them to the user's return path.
    pub(crate) fn follow_source(
        &mut self,
        open: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let origin = self.source_origin();
        let depth = self
            .active_session()
            .map_or(0, |s| s.document.tabs.source_path.len());
        let result = open(self);
        if let Some(s) = self.active_session_mut() {
            let tabs = &mut s.document.tabs;
            tabs.source_path.truncate(depth);
            if result.is_ok()
                && let Some(origin) = origin
            {
                let destination = tabs.place();
                tabs.source_path.push(ReturnPoint {
                    destination,
                    origin,
                });
            }
        }
        result
    }

    /// Keep the originating inspector selection and playhead on the return path.
    pub fn open_property_definition(&mut self, doc: DocumentId, definition: &str) -> Result<()> {
        self.follow_source(|editor| editor.open_function_definition(doc, definition))
    }

    pub fn open_function_source(&mut self, doc: DocumentId, route: &SourceRoute) -> Result<()> {
        self.follow_source(|this| this.open_source_route(doc, route))
    }

    fn open_source_route(&mut self, doc: DocumentId, route: &SourceRoute) -> Result<()> {
        ensure!(
            route.document == doc
                && self.active_id() == Some(doc)
                && self
                    .document()
                    .is_some_and(|d| d.model().content_id() == route.content),
            "Source changed"
        );
        if let Some(request) = route.request {
            ensure!(
                self.edit_target() == EditTarget::Result
                    && self
                        .presented_recipe()
                        .is_some_and(|(shown, _, _)| shown == request),
                "Frame changed"
            );
        }
        let source = &route.source;
        let origin = self.source_origin();
        self.pause_animation();
        match source.kind {
            S::Expression => {
                self.open_expression(doc, &source.owner)?;
                self.inspect_animation_resource(
                    doc,
                    ObjectRef::new(K::ExpressionEntry, &source.record),
                )?;
            }
            S::Cursor
            | S::Breath
            | S::AutoEyeBlink
            | S::MotionEffect
            | S::PhysicsInput
            | S::PhysicsOutput
            | S::PoseEntry
            | S::PoseLink
            | S::RigConstraint
            | S::Slider => {
                let current = self.document().unwrap().model();
                let (kind, id) = match source.kind {
                    S::Cursor => (K::Parameter, source.record.as_str()),
                    S::Breath => (K::Document, current.id()),
                    S::AutoEyeBlink | S::MotionEffect => {
                        (K::ModelParameterMember, source.record.as_str())
                    }
                    S::PhysicsInput => (K::PhysicsInput, source.record.as_str()),
                    S::PhysicsOutput if route.open_node => (
                        K::PhysicsNode,
                        source
                            .node
                            .as_deref()
                            .ok_or_else(|| anyhow!("Missing physics node"))?,
                    ),
                    S::PhysicsOutput => (K::PhysicsOutput, source.record.as_str()),
                    S::PoseEntry => (K::PoseEntry, source.record.as_str()),
                    S::PoseLink => (K::PoseLink, source.record.as_str()),
                    S::RigConstraint => (K::RigConstraint, source.owner.as_str()),
                    S::Slider => (
                        K::RigConstraint,
                        source
                            .owner
                            .strip_prefix("slider/")
                            .ok_or_else(|| anyhow!("Missing slider"))?,
                    ),
                    _ => unreachable!(),
                };
                let object = ObjectRef::new(kind, id);
                drop(current);
                self.enter_setup(doc)?;
                self.inspect_authoring_object(doc, object)?;
            }
            S::ConstraintInput
            | S::DrawOrder
            | S::SlotColor
            | S::Bone
            | S::Sequence
            | S::Attachment
                if route.input.is_none() =>
            {
                let kind =
                    match source.kind {
                        S::DrawOrder => {
                            if source.target.as_deref().is_some_and(|id| {
                                self.document().unwrap().model().slot(id).is_some()
                            }) {
                                K::Slot
                            } else {
                                K::Mesh
                            }
                        }
                        S::SlotColor => K::Slot,
                        S::ConstraintInput => K::RigConstraint,
                        S::Sequence => K::Mesh,
                        S::Attachment => K::Slot,
                        _ => K::Bone,
                    };
                let target = source
                    .target
                    .as_ref()
                    .ok_or_else(|| anyhow!("Missing target"))?;
                self.enter_setup(doc)?;
                self.inspect_authoring_object(doc, ObjectRef::new(kind, target))?;
            }
            S::Shape
            | S::Control
            | S::ConstraintInput
            | S::DrawOrder
            | S::SlotColor
            | S::Bone
            | S::Sequence
            | S::Attachment => {
                let axis = route
                    .input
                    .as_ref()
                    .ok_or_else(|| anyhow!("No parameter axis"))?;
                self.open_character_axis(doc, axis)?;
            }
            S::Motion => {
                let motion = self
                    .document()
                    .unwrap()
                    .animation_catalog()
                    .motions
                    .iter()
                    .find(|m| m.selection.clip_id == source.owner)
                    .map(|m| m.selection.clone())
                    .ok_or_else(|| anyhow!("Motion is no longer registered"))?;
                let local = origin.as_ref().map_or(0., |o| o.local);
                self.select_motion(doc, motion)?;
                self.seek_timeline(doc, local)?;
                if source.path.len() > 1 {
                    self.enter_function(doc, &source.path[0])?;
                } else if let Some(target) = &source.target {
                    let row = if self.document().unwrap().model().parameter(target).is_some() {
                        TimelineRowId::Channel(TimelineChannelId::Property(
                            StateProperty::Parameter {
                                parameter: target.clone(),
                            },
                        ))
                    } else {
                        TimelineRowId::Track(source.record.clone())
                    };
                    self.inspect_timeline_row(doc, &row)?;
                }
            }
        }
        Ok(())
    }

    fn return_index(&self) -> Option<usize> {
        let s = self.active_session()?;
        let tabs = &s.document.tabs;
        if tabs.source_path.is_empty() {
            return None;
        }
        let destination = tabs.place();
        tabs.source_path.iter().rposition(|point| {
            point.destination == destination
                && point.origin.tab.valid(s.document())
                && tabs
                    .entries
                    .iter()
                    .any(|t| t.definition == point.origin.tab.definition)
        })
    }

    pub fn can_return_to_function_source(&self) -> bool {
        self.return_index().is_some()
    }

    pub fn return_to_function_source(&mut self, doc: DocumentId) -> Result<()> {
        ensure!(
            self.active_id() == Some(doc) && self.can_return_to_function_source(),
            "Original function unavailable"
        );
        let index = self.return_index().unwrap();
        let saved = self.active_session().unwrap().document.tabs.source_path[index]
            .origin
            .clone();
        if let Some(object) = saved.setup_object {
            self.enter_setup(doc)?;
            self.inspect_authoring_object(doc, object)?;
            self.active_session_mut()
                .unwrap()
                .document
                .tabs
                .source_path
                .remove(index);
            return Ok(());
        }
        let definition = saved.tab.definition.clone();
        self.remember_cursor();
        let tabs = &mut self.active_session_mut().unwrap().document.tabs;
        *tabs
            .entries
            .iter_mut()
            .find(|t| t.definition == definition)
            .unwrap() = saved.tab.clone();
        self.activate_function_tab(doc, &definition)?;
        if let Some(view) = saved.view {
            self.update_function_view(doc, |v| *v = view)?;
        }
        if matches!(
            saved.tab.source,
            Source::Motion { .. } | Source::Expression(_)
        ) {
            if matches!(saved.tab.source, Source::Motion { .. }) {
                self.set_animation_preview_mode(doc, saved.preview)?;
            }
            let s = self.active_session_mut().unwrap();
            s.document.tabs.preview_cursor = saved.cursor;
            let a = &mut s.animation.playback;
            a.selection = saved.selection;
            a.expression = saved
                .expression
                .filter(|id| s.document.model().expression(id).is_some());
            a.expressions = saved
                .expressions
                .into_iter()
                .filter(|t| s.document.model().expression(&t.expression_id).is_some())
                .collect();
            a.time = saved.time;
            a.edit_time = saved.local;
            a.loop_position = saved.loop_position;
            a.rebuild();
        }
        self.active_session_mut()
            .unwrap()
            .document
            .tabs
            .source_path
            .remove(index);
        Ok(())
    }
}
