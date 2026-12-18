//! Reverse dependencies for a frozen document. Build only on explicit inspection.
//! Host records keep their native addresses even when their program is transient.
use super::*;
use crate::document::{ExpressionTarget, MotionTrackTarget, PosePartRef};
use crate::skeleton::{BoneChannel, Channel, ConstraintKind, RigConstraint};
use crate::state::DocumentState;
use serde::Serialize;
use std::collections::{BTreeSet, VecDeque};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    ConstraintInput,
    SlotColor,
    DrawOrder,
    Sequence,
    Attachment,
    Bone,
    RigConstraint,
    AutoEyeBlink,
    Motion,
    MotionEffect,
    Breath,
    Cursor,
    Expression,
    Control,
    PhysicsInput,
    PhysicsOutput,
    PoseEntry,
    PoseLink,
    Shape,
    Slider,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum SourceStatus {
    Available,
    Disabled,
    Unconfigured,
    Unresolved { runtime_id: String },
    Shadowed { first: String },
    MissingOwner,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FunctionSource {
    pub kind: SourceKind,
    /// Graph instance or host asset/group.
    pub owner: String,
    /// Root used for sampling. Private scenes have a distinct instance.
    pub instance: Option<String>,
    /// Application, expression entry, input/output, pose entry or link.
    pub record: String,
    pub target: Option<String>,
    pub channel: Option<Channel>,
    pub property: Option<PropertyKey>,
    pub mesh_channel: Option<crate::document::MeshAppearanceChannel>,
    pub inputs: Vec<String>,
    pub path: Vec<String>,
    pub definition: Option<String>,
    pub output: Option<String>,
    pub port: Option<String>,
    pub weight: Option<Argument>,
    pub node: Option<String>,
    pub status: SourceStatus,
}

impl FunctionSource {
    fn new(kind: SourceKind, owner: &str, record: &str, target: Option<&str>) -> Self {
        Self {
            kind,
            owner: owner.into(),
            instance: None,
            record: record.into(),
            target: target.map(str::to_owned),
            channel: None,
            property: None,
            mesh_channel: None,
            inputs: vec![],
            path: vec![],
            definition: None,
            output: None,
            port: None,
            weight: None,
            node: None,
            status: SourceStatus::Available,
        }
    }
}

#[derive(Default)]
struct Index {
    records: Vec<FunctionSource>,
    writers: HashMap<String, Vec<usize>>,
    sequence_writers: HashMap<String, Vec<usize>>,
    addresses: HashMap<String, Vec<usize>>,
}

// A solver has a single pose application, potentially writing several
// channels. Narrow it only for a channel lookup, not for whole-pose traces.
fn writes_channel(step: &RigConstraint, bone: &str, channel: BoneChannel) -> bool {
    use crate::skeleton::{PathRotation, ScaleYMode, TransformProperty as P};
    use BoneChannel::*;
    match &step.kind {
        ConstraintKind::Ik { scale_y } => {
            channel == Rotation
                || (step.bones.first().is_some_and(|id| id == bone)
                    && (channel == ScaleX || (channel == ScaleY && *scale_y != ScaleYMode::None)))
        }
        ConstraintKind::Transform { mappings, .. } => mappings.iter().any(|m| {
            channel
                == match m.to {
                    P::Rotate => Rotation,
                    P::X => X,
                    P::Y => Y,
                    P::ScaleX => ScaleX,
                    P::ScaleY => ScaleY,
                    P::ShearY => ShearY,
                }
        }),
        ConstraintKind::Path { rotation, .. } => {
            matches!(channel, X | Y | Rotation)
                || (channel == ScaleX && *rotation == PathRotation::ChainScale)
        }
        ConstraintKind::Physics(cfg) => match channel {
            X => cfg.translation[0] != 0.,
            Y => cfg.translation[1] != 0.,
            Rotation => cfg.rotate != 0.,
            ShearX => cfg.shear != 0.,
            ShearY => false,
            ScaleX => cfg.scale != 0.,
            ScaleY => cfg.scale != 0. && cfg.scale_y != ScaleYMode::None,
        },
        // These steps have explicit channel applications of their own.
        ConstraintKind::Function { .. } | ConstraintKind::Slider { .. } => false,
    }
}

impl Index {
    fn push(&mut self, row: FunctionSource) {
        let i = self.records.len();
        if let Some(target) = &row.target {
            self.writers.entry(target.clone()).or_default().push(i);
        }
        for id in [Some(&row.owner), Some(&row.record), row.node.as_ref()]
            .into_iter()
            .flatten()
        {
            self.addresses.entry(id.clone()).or_default().push(i);
        }
        if row.kind == SourceKind::Slider {
            if let Some(id) = row.owner.strip_prefix("slider/") {
                self.addresses.entry(id.into()).or_default().push(i);
            }
        }
        self.records.push(row);
    }

    // Only the initial lookup may be by authoring address. Following inputs
    // must never pull in unrelated outputs on the same instance.
    fn upstream(
        mut self,
        doc: &DocumentState,
        object: &str,
        channel: Option<Channel>,
    ) -> Vec<FunctionSource> {
        let mut queue = VecDeque::new();
        for &i in self.writers.get(object).into_iter().flatten() {
            let row = &mut self.records[i];
            if let Some(Channel::Bone(ch)) = channel {
                if row.kind == SourceKind::RigConstraint
                    && row.channel.is_none()
                    && doc
                        .skeletal_constraint(&row.owner)
                        .is_some_and(|s| writes_channel(s, object, ch))
                {
                    row.channel = channel;
                }
            }
            if channel.is_none() || row.channel == channel {
                queue.push_back(i);
            }
        }
        if channel.is_none() {
            queue.extend(self.addresses.get(object).into_iter().flatten().copied());
            // A linked table reads the source's frame, not all of its mesh writes.
            if let Some((source, _)) = doc.sequence_binding(object) {
                if source != object {
                    queue.extend(
                        self.sequence_writers
                            .get(source)
                            .into_iter()
                            .flatten()
                            .copied(),
                    );
                }
            }
        }
        let mut seen = HashSet::new();
        let mut targets = HashSet::new();
        let mut result = Vec::new();
        while let Some(i) = queue.pop_front() {
            if !seen.insert(i) {
                continue;
            }
            let row = &self.records[i];
            for input in &row.inputs {
                if targets.insert(input) {
                    queue.extend(self.writers.get(input).into_iter().flatten().copied());
                }
            }
            result.push(row.clone());
        }
        result
    }

    fn graph(&mut self, doc: &DocumentState, program: &FunctionProgram) -> Result<(), Status> {
        for (id, instance) in program.instances() {
            let root = &instance.function_id;
            let Some(FunctionDef::Composite(body)) = program.definition(root) else {
                continue;
            };
            let schedule = &program.schedules[root];
            for app in &instance.applications {
                if let Some((step, bone)) = id
                    .strip_prefix("rig/")
                    .and_then(|key| doc.skeletal_constraint(key))
                    .zip(app.rotation_bone())
                {
                    if let crate::skeleton::ConstraintKind::Function { inputs, .. } = &step.kind {
                        let mut row = FunctionSource::new(
                            SourceKind::RigConstraint,
                            &step.id,
                            &app.id,
                            Some(bone),
                        );
                        row.instance = Some(id.clone());
                        row.path = program.output_path(root, &app.output_id)?;
                        row.output = Some(app.output_id.clone());
                        row.definition = Some(step.target.clone());
                        row.weight = app.bone_weight.clone();
                        row.channel = Some(Channel::Bone(crate::skeleton::BoneChannel::Rotation));
                        row.inputs = program
                            .output_inputs(root, &app.output_id)
                            .into_iter()
                            .flatten()
                            .filter_map(|port| match &inputs[port] {
                                crate::skeleton::SolverSource::Parameter { parameter } => {
                                    Some(parameter.clone())
                                }
                                crate::skeleton::SolverSource::LocalRotation { bone } => {
                                    Some(bone.clone())
                                }
                                _ => None,
                            })
                            .collect();
                        self.push(row);
                        continue;
                    }
                }
                if let Target::Rig { binding } = &app.target {
                    let mut inputs = vec![app.id.clone(), binding.target.clone()];
                    if let Some(slot) = doc.slot(&binding.target) {
                        let mut sources = BTreeSet::from([slot.bone_id.as_str()]);
                        for member in &slot.members {
                            let Some(shape) = member.control() else {
                                continue;
                            };
                            if !matches!(shape.kind, crate::skeleton::ControlKind::Path { .. }) {
                                continue;
                            }
                            sources.insert(member.target_id());
                            for v in shape.skinning.iter().flat_map(|s| &s.vertices) {
                                sources
                                    .extend(v.influences.iter().map(|i| i.bind.bone_id.as_str()));
                            }
                        }
                        inputs.extend(sources.into_iter().map(str::to_owned));
                    }
                    if inputs.len().saturating_mul(binding.bones.len()) > 100_000 {
                        return Err(Status::error("RESOURCE_LIMIT", "Too many rig dependencies"));
                    }
                    for bone in &binding.bones {
                        let mut row = FunctionSource::new(
                            SourceKind::RigConstraint,
                            &app.id,
                            &app.id,
                            Some(bone),
                        );
                        row.instance = Some(id.clone());
                        row.path = program.output_path(root, &app.output_id)?;
                        row.output = Some(app.output_id.clone());
                        row.definition = Some(program.definition_at(root, &row.path)?.into());
                        row.inputs = inputs.clone();
                        self.push(row);
                    }
                    continue;
                }
                let (target, status) = match &app.target {
                    Target::Motion {
                        channel: MotionTrackTarget::Unresolved { runtime_id, .. },
                    } => (
                        None,
                        SourceStatus::Unresolved {
                            runtime_id: runtime_id.clone(),
                        },
                    ),
                    Target::Motion {
                        channel: MotionTrackTarget::Unspecified,
                    } => (None, SourceStatus::Unconfigured),
                    Target::Motion {
                        channel: MotionTrackTarget::Model { runtime_id },
                    } => (
                        doc.motion_effect(runtime_id)
                            .map(|g| g.binding.owner.as_str()),
                        SourceStatus::Available,
                    ),
                    other => (target_id(other), SourceStatus::Available),
                };
                let kind = if id == CHARACTER_INSTANCE {
                    match &app.target {
                        Target::Steps { property } => match property {
                            StepTarget::Attachment { .. } => SourceKind::Attachment,
                            StepTarget::Sequence { .. } => SourceKind::Sequence,
                            _ => SourceKind::DrawOrder,
                        },
                        Target::Control { .. } => SourceKind::Control,
                        Target::Motion {
                            channel: MotionTrackTarget::MeshAppearance { .. },
                        } => SourceKind::Shape,
                        Target::Timeline {
                            channel: TimelineTarget::Sequence { .. },
                        } => SourceKind::Sequence,
                        Target::Timeline {
                            channel: TimelineTarget::Attachment { .. },
                        } => SourceKind::Attachment,
                        Target::Timeline {
                            channel:
                                TimelineTarget::Scalar {
                                    channel: Channel::Constraint(_),
                                    ..
                                },
                        } => SourceKind::ConstraintInput,
                        Target::Timeline {
                            channel:
                                TimelineTarget::Scalar {
                                    channel: Channel::Bone(_),
                                    ..
                                },
                        } => SourceKind::Bone,
                        Target::Timeline {
                            channel: TimelineTarget::Scalar { .. },
                        } => SourceKind::SlotColor,
                        Target::Timeline {
                            channel: TimelineTarget::MeshDeform { .. },
                        }
                        | Target::Bone { .. }
                        | Target::MeshDomain { .. }
                        | Target::Property { .. }
                        | Target::Part { .. }
                        | Target::Delta { .. }
                        | Target::Rotation { .. }
                        | Target::Warp { .. }
                        | Target::Glue { .. }
                        | Target::Offscreen { .. } => SourceKind::Shape,
                        Target::Timeline { .. }
                        | Target::Pose { .. }
                        | Target::PoseLink { .. }
                        | Target::Motion { .. }
                        | Target::Expression { .. }
                        | Target::Physics { .. }
                        | Target::Rig { .. }
                        | Target::Breath { .. }
                        | Target::Cursor { .. }
                        | Target::EffectMember { .. } => continue,
                    }
                } else if matches!(app.target, Target::Cursor { .. }) {
                    SourceKind::Cursor
                } else if matches!(app.target, Target::Breath { .. }) {
                    SourceKind::Breath
                } else if id.starts_with("slider/") {
                    SourceKind::Slider
                } else if doc.motion_source(id).is_some() {
                    SourceKind::Motion
                } else {
                    continue;
                }; // private source scenes never write to the character
                let mut row = FunctionSource::new(kind, id, &app.id, target);
                row.property = app.target.property_key();
                row.mesh_channel = app.mesh_appearance().map(|(_, c)| c);
                if let Target::Steps {
                    property: StepTarget::Sequence { mesh: attachment },
                }
                | Target::Timeline {
                    channel: TimelineTarget::Sequence { attachment },
                } = &app.target
                {
                    self.sequence_writers
                        .entry(attachment.clone())
                        .or_default()
                        .push(self.records.len());
                }
                if let Target::Timeline {
                    channel: TimelineTarget::Scalar { channel, .. },
                } = &app.target
                {
                    row.channel = Some(*channel);
                }
                if let Target::Motion {
                    channel: MotionTrackTarget::PartOpacity { part_id },
                } = &app.target
                {
                    if let Some(parameter) = doc.real_parameter_for_part(part_id) {
                        // Keep the authored part address searchable. Upstream
                        // traversal must follow the actual parameter write.
                        self.addresses
                            .entry(part_id.clone())
                            .or_default()
                            .push(self.records.len());
                        row.target = Some(parameter.id.clone());
                    }
                }
                row.instance = Some(id.clone());
                row.status = if kind == SourceKind::Cursor
                    && matches!(
                        instance.drivers.get("axis"),
                        Some(Driver::Cursor {
                            axis: crate::document::CursorPreviewAxis::Disabled
                        })
                    ) {
                    SourceStatus::Disabled
                } else {
                    status
                };
                if let Some(slider) = id
                    .strip_prefix("slider/")
                    .and_then(|id| doc.skeletal_constraint(id))
                {
                    row.inputs.push(slider.id.clone());
                    if let crate::skeleton::ConstraintKind::Slider {
                        source: crate::skeleton::SliderSource::Bone { bone, .. },
                        ..
                    } = &slider.kind
                    {
                        row.inputs.push(bone.clone());
                    }
                }
                row.output = Some(app.output_id.clone());
                let (path, definition, port) = program.output_source(root, &app.output_id)?;
                row.path = path;
                row.definition = Some(definition.into());
                row.port = Some(port.into());
                row.weight = app.weight().cloned();
                if id == CHARACTER_INSTANCE {
                    let (source, export) = schedule.export(body, &app.output_id)?;
                    let mut stack = vec![(source.id.as_str(), export.output_id.as_str())];
                    if let Some(Argument::Output { call_id, output_id }) = &row.weight {
                        stack.push((call_id, output_id));
                    }
                    let mut inputs = BTreeSet::new();
                    let mut seen = HashSet::new();
                    while let Some((call, output)) = stack.pop() {
                        if !seen.insert((call, output)) {
                            continue;
                        }
                        let c = &body.calls[schedule.calls[call]];
                        for (formal, arg) in &c.arguments {
                            if !Schedule::reads(&program.schedules, c, formal, output) {
                                continue;
                            }
                            match arg {
                                Argument::Input(input) => {
                                    inputs.insert(input.clone());
                                }
                                Argument::Output { call_id, output_id } => {
                                    stack.push((call_id, output_id))
                                }
                                Argument::Constant { .. } => {}
                            }
                        }
                        if let Some(w) = &c.weights {
                            stack.extend(
                                w.table
                                    .iter()
                                    .chain(&w.constraints)
                                    .map(|id| (id.as_str(), "")),
                            );
                        }
                    }
                    row.inputs = inputs.into_iter().collect();
                }
                if matches!(
                    app.target,
                    Target::Timeline {
                        channel: TimelineTarget::DrawOrder
                    }
                ) {
                    if let Some(FunctionDef::Timeline(Timeline::DrawOrder(keys))) = row
                        .definition
                        .as_deref()
                        .and_then(|leaf| program.definition(leaf))
                    {
                        let members = keys
                            .iter()
                            .flat_map(|k| k.values.keys().chain(k.mesh_values.keys()))
                            .collect::<BTreeSet<_>>();
                        for member in members {
                            let mut entry = row.clone();
                            entry.target = Some(member.clone());
                            self.push(entry);
                        }
                        continue;
                    }
                }
                self.push(row);
            }
        }
        Ok(())
    }

    fn hosts(&mut self, doc: &DocumentState, program: &FunctionProgram) {
        for name in crate::document::MOTION_EFFECT_GROUPS {
            let Some(effect) = doc.motion_effect(name) else {
                continue;
            };
            let id = &effect.binding.owner;
            for (i, app) in effect.applications.iter().enumerate() {
                use crate::document::ModelTargetRef;
                let Target::EffectMember { member } = &app.target else {
                    unreachable!()
                };
                let mut row =
                    FunctionSource::new(SourceKind::MotionEffect, id, &app.id, member.object_id());
                row.path.push(id.clone());
                row.inputs.push(id.clone());
                row.output = Some(app.output_id.clone());
                row.instance = Some(effect.binding.instance_id.clone());
                row.definition = Some(format!("{}/mix", effect.binding.instance_id));
                row.status = match member {
                    ModelTargetRef::Unresolved { runtime_id } => SourceStatus::Unresolved {
                        runtime_id: runtime_id.clone(),
                    },
                    ModelTargetRef::Unspecified => SourceStatus::Unconfigured,

                    _ => SourceStatus::Available,
                };
                if name == "EyeBlink" {
                    let mut auto = row.clone();
                    auto.kind = SourceKind::AutoEyeBlink;
                    auto.instance = Some("interactive/eye_blink".into());
                    auto.definition = Some("interactive/eye_blink/generator".into());
                    auto.path = vec!["sample".into()];
                    auto.inputs.clear();
                    self.push(auto);
                }
                if i >= 64 && row.status == SourceStatus::Available {
                    row.status = SourceStatus::Disabled;
                }
                self.push(row);
            }
        }
        for id in doc.expression_order() {
            let source = doc.expression_function(id).unwrap();
            let mut first = HashMap::new();
            for contribution in &source.calls {
                let e = &contribution.application;
                let Target::Expression { parameter, .. } = &e.target else {
                    unreachable!()
                };
                let mut row = FunctionSource::new(SourceKind::Expression, id, &e.id, None);
                row.instance = Some(doc.expression_binding(id).unwrap().instance_id.clone());
                row.output = Some(e.output_id.clone());
                if let Some(link) = source
                    .links
                    .values()
                    .find(|l| l.outputs.contains_key(&e.id))
                {
                    let root = row.instance.as_deref().unwrap();
                    row.path = program
                        .output_path(root, &e.output_id)
                        .expect("validated expression output");
                    row.definition = Some(link.function.clone());
                    row.inputs = program
                        .output_inputs(root, &e.output_id)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|id| id.strip_prefix("before/").unwrap_or(id).to_owned())
                        .collect();
                } else {
                    row.path.push(contribution.call.id.clone());
                    if let Some(c) = contribution.curve() {
                        row.inputs.push(c.input_id.clone());
                    }
                    row.definition = Some(contribution.call.function_id.clone());
                }
                row.status = match parameter {
                    ExpressionTarget::Resolved { parameter_id } => {
                        row.target = Some(parameter_id.clone());
                        let first_id = first.entry(parameter_id).or_insert(&e.id);
                        if **first_id == e.id {
                            SourceStatus::Available
                        } else {
                            SourceStatus::Shadowed {
                                first: (**first_id).clone(),
                            }
                        }
                    }
                    ExpressionTarget::Unspecified => SourceStatus::Unconfigured,
                    ExpressionTarget::Unresolved { runtime_id } => SourceStatus::Unresolved {
                        runtime_id: runtime_id.clone(),
                    },
                };
                self.push(row);
            }
        }
        if let Some(asset) = doc.physics() {
            use zipzi_contract::physics_document::PhysicsTarget;
            let root = &doc.physics_binding().unwrap().instance_id;
            let FunctionDef::Composite(body) = program.definition(root).unwrap() else {
                unreachable!()
            };
            for (group, call) in asset.data.settings.iter().zip(&body.calls) {
                let status = |target: &PhysicsTarget| match target {
                    PhysicsTarget::Resolved { .. } if !group.enabled => SourceStatus::Disabled,
                    PhysicsTarget::Resolved { .. } => SourceStatus::Available,
                    PhysicsTarget::Unresolved { runtime_id } => SourceStatus::Unresolved {
                        runtime_id: runtime_id.clone(),
                    },
                    PhysicsTarget::Unspecified => SourceStatus::Unconfigured,
                };
                for i in &group.inputs {
                    let mut row = FunctionSource::new(
                        SourceKind::PhysicsInput,
                        &group.id,
                        &i.id,
                        Some(&group.id),
                    );
                    row.instance = Some(root.clone());
                    row.definition = Some(call.function_id.clone());
                    row.path.push(group.id.clone());
                    row.status = status(&i.source);
                    row.inputs
                        .extend(i.source.parameter_id().map(str::to_owned));
                    self.push(row);
                }
                for o in &group.outputs {
                    let mut row = FunctionSource::new(
                        SourceKind::PhysicsOutput,
                        &group.id,
                        &o.id,
                        o.destination.parameter_id(),
                    );
                    row.instance = Some(root.clone());
                    row.definition = Some(call.function_id.clone());
                    row.path.push(group.id.clone());
                    row.output = Some(o.id.clone());
                    row.inputs.push(group.id.clone());
                    row.node = Some(o.node_id.clone());
                    row.status = status(&o.destination);
                    self.push(row);
                }
            }
        }
        if let Some(pose) = doc.pose() {
            let root = &doc.pose_binding().unwrap().instance_id;
            let FunctionDef::Composite(body) = program.definition(root).unwrap() else {
                unreachable!()
            };
            for (group, call) in pose.groups.iter().zip(&body.calls) {
                for e in &group.entries {
                    let part = |kind, id: &str, p: &PosePartRef| {
                        let mut row = FunctionSource::new(kind, &group.id, id, None);
                        row.path.push(call.id.clone());
                        row.definition = Some(call.function_id.clone());
                        row.instance = Some(root.clone());
                        row.output = Some(e.id.clone());
                        match p {
                            PosePartRef::Resolved { part_id } => row.target = Some(part_id.clone()),
                            PosePartRef::Unspecified => row.status = SourceStatus::Unconfigured,
                            PosePartRef::Unresolved { runtime_id } => {
                                row.status = SourceStatus::Unresolved {
                                    runtime_id: runtime_id.clone(),
                                }
                            }
                        }
                        row
                    };
                    let mut row = part(SourceKind::PoseEntry, &e.id, &e.part);
                    if let Some(id) = &row.target {
                        let control = doc.real_parameter_for_part(id);
                        row.inputs.push(control.map_or(id, |p| &p.id).clone());
                    }
                    let source = row.target.clone();
                    self.push(row);
                    for link in e.links.iter().flatten() {
                        let mut row = part(SourceKind::PoseLink, &link.id, &link.target);
                        if let Some(id) = &source {
                            row.inputs.push(id.clone());
                        } else {
                            row.status = SourceStatus::MissingOwner;
                        }
                        self.push(row);
                    }
                }
            }
        }
    }
}

fn target_id(target: &Target) -> Option<&str> {
    use MotionTrackTarget as M;
    use TimelineTarget as T;
    Some(match target {
        Target::Property { key, .. } => return key.object(),
        Target::Steps { property } => property.object(),
        Target::Cursor { parameter: id }
        | Target::Breath { parameter: id }
        | Target::Control { input_id: id, .. }
        | Target::MeshDomain { mesh_id: id }
        | Target::Part { part_id: id }
        | Target::Delta { target_id: id, .. }
        | Target::Warp { transform_id: id }
        | Target::Rotation { transform_id: id }
        | Target::Bone { bone_id: id }
        | Target::Glue { glue_id: id }
        | Target::Offscreen {
            offscreen_id: id, ..
        } => id,
        Target::Motion {
            channel:
                M::Parameter { parameter_id: id }
                | M::PartOpacity { part_id: id }
                | M::MeshAppearance { mesh_id: id, .. },
        } => id,
        Target::Timeline {
            channel:
                T::Scalar { target: id, .. }
                | T::Attachment { slot: id }
                | T::Sequence { attachment: id }
                | T::MeshDeform { mesh: id }
                | T::SourceDeform { attachment: id }
                | T::PhysicsReset { constraint: id },
        } => id,
        _ => return None,
    })
}

impl DocumentState {
    /// Query possible writers without activating an expression, sampling a
    /// motion or advancing a solver. Returned order is breadth-first by use.
    pub fn function_sources(&self, object: &str) -> Result<Vec<FunctionSource>, Status> {
        self.function_sources_for(object, None)
    }

    /// Limit the first hop to a concrete channel. Upstream parameter edges
    /// still follow the actual writer regardless of its own target type.
    pub fn function_sources_for(
        &self,
        object: &str,
        channel: Option<Channel>,
    ) -> Result<Vec<FunctionSource>, Status> {
        let mut index = Index::default();
        let program = self.function_snapshot()?;
        index.graph(self, &program)?;
        index.hosts(self, &program);
        Ok(index.upstream(self, object, channel))
    }
}
