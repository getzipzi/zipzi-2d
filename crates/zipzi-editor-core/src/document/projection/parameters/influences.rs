//! Directed dependencies. References (including IK goals) are never
//! traversed backwards as if they were writes.
use super::*;
use crate::RelationKind as R;
use zipzi_core::{
    document::{ExpressionTarget, PosePartRef},
    function::{StepTarget, Target, TimelineTarget},
    skeleton::{ConstraintKind, SliderSource, SolverSource},
};

fn parameter(id: &str) -> ObjectRef {
    ObjectRef::new(K::Parameter, id)
}

impl Builder {
    fn edge(&mut self, from: ObjectRef, to: ObjectRef) {
        self.downstream.entry(from).or_default().push(to);
    }

    pub(super) fn influences(&mut self, model: &DocumentState, objects: &ObjectIndex) {
        for r in objects.model_relations() {
            match r.kind {
                R::DeformParent | R::Skinning => self.edge(r.target.clone(), r.source.clone()),
                R::GlueA | R::GlueB => self.edge(r.source.clone(), r.target.clone()),
                R::PartOwner if matches!(r.source.kind, K::Part | K::Mesh) => {
                    self.edge(r.target.clone(), r.source.clone());
                    if let Some(os) = model.offscreen_for_part(&r.target.id) {
                        self.edge(ObjectRef::new(K::Offscreen, &os.id), r.source.clone());
                    }
                }
                R::PhysicsInput
                    if r.source.kind == K::PhysicsGroup && r.target.kind == K::Parameter =>
                {
                    self.computed
                        .entry(r.target.id.clone())
                        .or_default()
                        .push(r.source.clone());
                }
                R::PhysicsOutput
                    if r.source.kind == K::PhysicsGroup && r.target.kind == K::Parameter =>
                {
                    self.edge(r.source.clone(), r.target.clone());
                }
                _ => {}
            }
        }

        for source in &mut self.sources {
            if let Some(ParameterRowId::Grid(binding)) = &source.row {
                source.outputs.extend(objects.surface_drivers(binding));
            }
        }
        self.parts(model);
        self.constraints(model);
        self.expressions(model);

        let mut sequences = HashMap::<&str, Vec<ObjectRef>>::new();
        for mesh in model.mesh_order() {
            if let Some(slot) = model.slot_for_mesh(mesh) {
                self.edge(
                    ObjectRef::new(K::Slot, &slot.id),
                    ObjectRef::new(K::Mesh, mesh),
                );
            }
            if let Some((source, _)) = model.sequence_binding(mesh)
                && source != mesh
            {
                sequences
                    .entry(source)
                    .or_default()
                    .push(ObjectRef::new(K::Mesh, mesh));
            }
        }
        // Linked meshes read only the sequence selection, not every
        // independent appearance or deformation of the source mesh.
        for app in model.function_applications(zipzi_core::function::CHARACTER_INSTANCE) {
            if let Some(StepTarget::Sequence { mesh }) = app.target.selection()
                && let Some(users) = sequences.get(mesh.as_str())
            {
                for s in &mut self.sources {
                    if matches!(&s.row, Some(ParameterRowId::Grid(id)) if id == &app.id) {
                        s.outputs.extend_from_slice(users);
                    }
                }
            }
        }
        // Allow another parameter to reach the downstream consumers of Q.
        // Direct edges are seeds, not indirect matches for their own axis.
        for (id, axis) in &self.axes {
            let next = self.downstream.entry(parameter(id)).or_default();
            for &i in &axis.direct {
                let s = &self.sources[i];
                next.push(s.target.clone());
                next.extend(s.outputs.iter().cloned());
                next.extend(
                    s.aliases
                        .iter()
                        .filter(|t| matches!(t.kind, K::Part | K::Parameter))
                        .cloned(),
                );
            }
        }
        for (id, targets) in &self.computed {
            if self.visuals.contains_key(id) {
                self.axes.entry(id.clone()).or_default();
                self.downstream
                    .entry(parameter(id))
                    .or_default()
                    .extend_from_slice(targets);
            }
        }
        for (id, axis) in &mut self.axes {
            let mut queue = VecDeque::new();
            for &i in &axis.direct {
                let s = &self.sources[i];
                for start in std::iter::once(&s.target).chain(&s.aliases) {
                    queue.extend(
                        self.downstream
                            .get(start)
                            .into_iter()
                            .flatten()
                            .filter(|next| **next != s.target && !s.aliases.contains(next))
                            .map(|next| (next, start)),
                    );
                }
                queue.extend(s.outputs.iter().map(|next| (next, &s.target)));
            }
            let root = parameter(id);
            queue.extend(
                self.computed
                    .get(id)
                    .into_iter()
                    .flatten()
                    .map(|t| (t, &root)),
            );
            while let Some((target, via)) = queue.pop_front() {
                if target == &root || axis.indirect.contains_key(target) {
                    continue;
                }
                axis.indirect.insert(target.clone(), via.clone());
                queue.extend(
                    self.downstream
                        .get(target)
                        .into_iter()
                        .flatten()
                        .map(|t| (t, via)),
                );
            }
        }
    }

    fn parts(&mut self, model: &DocumentState) {
        let mut aliases = HashMap::new();
        for id in model.part_order() {
            if let Some(p) = model.real_parameter_for_part(id) {
                let part = ObjectRef::new(K::Part, id);
                aliases.insert(parameter(&p.id), part.clone());
                let source = self.source(part, None);
                self.axis(source, &p.id, [], "", None);
            }
        }
        for s in &mut self.sources {
            // A Part order grid never writes its opacity parameter.
            if s.target.kind == K::Parameter
                && let Some(part) = aliases.get(&s.target)
            {
                s.aliases.push(part.clone());
            }
        }
        if let Some(pose) = model.pose() {
            for group in &pose.groups {
                for entry in &group.entries {
                    let PosePartRef::Resolved { part_id } = &entry.part else {
                        continue;
                    };
                    let Some(p) = model.real_parameter_for_part(part_id) else {
                        continue;
                    };
                    for link in entry.links.iter().flatten() {
                        if let PosePartRef::Resolved { part_id } = &link.target {
                            self.computed
                                .entry(p.id.clone())
                                .or_default()
                                .push(ObjectRef::new(K::Part, part_id));
                        }
                    }
                }
            }
        }
    }

    fn constraints(&mut self, model: &DocumentState) {
        for id in model.skeletal_constraint_order() {
            let Some(c) = model.skeletal_constraint(id) else {
                continue;
            };
            let constraint = ObjectRef::new(K::RigConstraint, id);
            let bone = |id: &str| ObjectRef::new(K::Bone, id);
            match &c.kind {
                ConstraintKind::Function {
                    inputs, outputs, ..
                } => {
                    for (driven, output) in c.bones.iter().zip(outputs) {
                        let Some(ports) = model
                            .function_program()
                            .and_then(|p| p.output_inputs(&c.target, &output.port))
                        else {
                            continue;
                        };
                        for port in ports {
                            match inputs.get(port) {
                                Some(SolverSource::Parameter { parameter }) => {
                                    let source = self.source(constraint.clone(), None);
                                    self.sources[source].outputs.push(bone(driven));
                                    self.axis(source, parameter, [], "", None);
                                }
                                Some(SolverSource::LocalRotation { bone: input }) => {
                                    self.edge(bone(input), bone(driven))
                                }
                                _ => {}
                            }
                        }
                    }
                }
                ConstraintKind::Slider { source, .. } => {
                    if let SliderSource::Bone { bone: input, .. } = source {
                        self.edge(bone(input), constraint.clone());
                    }
                    let instance = zipzi_core::function::slider_instance(id);
                    let Some(slider) = model
                        .function_program()
                        .and_then(|p| p.instances().get(&instance))
                    else {
                        continue;
                    };
                    for app in &slider.applications {
                        let target = match &app.target {
                            Target::Property { key, .. } => functions::target(model, key),
                            Target::Timeline {
                                channel: TimelineTarget::SourceDeform { attachment },
                            } => Some(ObjectRef::new(K::Mesh, attachment)),
                            Target::Timeline {
                                channel: TimelineTarget::PhysicsReset { constraint },
                            } => Some(ObjectRef::new(K::RigConstraint, constraint)),
                            _ => None,
                        };
                        if let Some(t) = target {
                            self.edge(constraint.clone(), t)
                        }
                    }
                }
                _ => {
                    match &c.kind {
                        ConstraintKind::Ik { .. } | ConstraintKind::Transform { .. } => {
                            self.edge(bone(&c.target), constraint.clone())
                        }
                        ConstraintKind::Path { .. } => {
                            self.edge(ObjectRef::new(K::Slot, &c.target), constraint.clone())
                        }
                        _ => {}
                    }
                    for driven in &c.bones {
                        self.edge(constraint.clone(), bone(driven));
                    }
                }
            }
        }
    }

    fn expressions(&mut self, model: &DocumentState) {
        if model.expression_order().is_empty() {
            return;
        }
        let Ok(snapshot) = model.function_snapshot() else {
            return;
        };
        for id in model.expression_order() {
            let Some(binding) = model.expression_binding(id) else {
                continue;
            };
            let Some(instance) = snapshot.instances().get(&binding.instance_id) else {
                continue;
            };
            for app in &instance.applications {
                let Target::Expression {
                    parameter: ExpressionTarget::Resolved { parameter_id },
                    ..
                } = &app.target
                else {
                    continue;
                };
                for input in snapshot
                    .output_inputs(&instance.function_id, &app.output_id)
                    .into_iter()
                    .flatten()
                {
                    if let Some(axis) = input.strip_prefix("before/") {
                        self.computed
                            .entry(axis.into())
                            .or_default()
                            .push(parameter(parameter_id));
                    }
                }
            }
        }
    }
}
