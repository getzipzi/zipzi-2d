//! Solver configuration is independent of bone identity. Ordering, activation
//! and animated values stay with the owning constraint.
use super::*;
use crate::function::{
    slider_instance, Application, Call, Composite, Export, FunctionDef, FunctionGraph, Instance,
    RigBinding, RigSolverDef, Stage, StageBinding, Target,
};
use crate::skeleton::{ConstraintKind, RigConstraint};

#[derive(Debug, PartialEq)]
pub(crate) enum ConstraintSource {
    Host(RigConstraint),
    Solver(ConstraintUse),
}

#[derive(Debug, PartialEq)]
pub(crate) struct ConstraintUse {
    pub binding: StageBinding,
    pub name: String,
    pub skin_required: bool,
    pub definition: Arc<RigSolverDef>,
    pub application: Application,
}

impl FunctionPayload for RigConstraint {
    type Source = ConstraintSource;
    type Layout = Option<Arc<Self::Source>>;
    fn into_source(self, previous: Self::Layout) -> Self::Source {
        if !crate::function::is_solver_call(&self.kind) {
            return ConstraintSource::Host(self);
        }
        let RigConstraint {
            id,
            name,
            skin_required,
            target,
            bones,
            globals,
            setup,
            legacy_spine_42,
            kind,
        } = self;
        let config = RigSolverDef {
            solver: kind,
            legacy_spine_42,
        };
        let definition = match previous.as_deref() {
            Some(ConstraintSource::Solver(old)) if *old.definition == config => {
                old.definition.clone()
            }
            _ => Arc::new(config),
        };
        let binding = StageBinding {
            owner: id.clone(),
            phase: Stage::Skeletal,
            instance_id: format!("rig/{id}"),
        };
        let application = Application {
            id,
            output_id: "pose".into(),
            rotation_weight: None,
            control: None,
            target: Target::Rig {
                binding: Box::new(RigBinding {
                    target,
                    bones,
                    setup,
                    globals,
                }),
            },
        };
        ConstraintSource::Solver(ConstraintUse {
            binding,
            name,
            skin_required,
            definition,
            application,
        })
    }
    fn project(source: &Self::Source) -> Self {
        match source {
            ConstraintSource::Host(v) => v.clone(),
            ConstraintSource::Solver(c) => {
                let Target::Rig { binding } = &c.application.target else {
                    unreachable!()
                };
                RigConstraint {
                    id: c.binding.owner.clone(),
                    name: c.name.clone(),
                    skin_required: c.skin_required,
                    target: binding.target.clone(),
                    bones: binding.bones.clone(),
                    setup: binding.setup.clone(),
                    globals: binding.globals.clone(),
                    legacy_spine_42: c.definition.legacy_spine_42,
                    kind: c.definition.solver.clone(),
                }
            }
        }
    }
}

impl DocumentState {
    pub fn constraint_binding(&self, id: &str) -> Option<StageBinding> {
        match self.content.skeletal_constraints.get(id)?.source()? {
            ConstraintSource::Solver(c) => Some(c.binding.clone()),
            ConstraintSource::Host(c) if matches!(c.kind, ConstraintKind::Function { .. }) => {
                Some(StageBinding {
                    owner: id.into(),
                    instance_id: format!("rig/{id}"),
                    phase: Stage::Skeletal,
                })
            }
            ConstraintSource::Host(c) if matches!(c.kind, ConstraintKind::Slider { .. }) => {
                Some(StageBinding {
                    owner: id.into(),
                    instance_id: slider_instance(id),
                    phase: Stage::Slider,
                })
            }
            _ => None,
        }
    }
    pub(super) fn has_solver_calls(&self) -> bool {
        self.content
            .skeletal_constraints
            .ordered()
            .any(|c| !matches!(c.kind, ConstraintKind::Slider { .. }))
    }
    pub(super) fn append_solvers(&self, graph: &mut FunctionGraph) -> Result<(), Status> {
        for record in self.content.skeletal_constraints.ordered() {
            if let ConstraintKind::Function {
                inputs, outputs, ..
            } = &record.kind
            {
                use crate::function::{Argument, Domain, Driver, Input, TimelineTarget, Unit};
                use crate::skeleton::{BoneChannel, Channel, SolverSource as Source};
                let id = format!("rig/{}", record.id);
                let mut call = Call {
                    id: "apply".into(),
                    function_id: record.target.clone(),
                    ..Default::default()
                };
                let mut root = Composite::default();
                let mut instance = Instance {
                    function_id: id.clone(),
                    drivers: Default::default(),
                    applications: vec![],
                };
                for (port, arg) in inputs {
                    let (driver, unit) = match arg {
                        Source::Constant { unit, value } => {
                            call.arguments.insert(
                                port.clone(),
                                Argument::Constant {
                                    unit: *unit,
                                    value: *value,
                                },
                            );
                            continue;
                        }
                        Source::LocalRotation { bone } => {
                            (Driver::LocalRotation { bone: bone.clone() }, Unit::Degrees)
                        }
                        Source::Parameter { parameter } => (
                            Driver::SolverParameter {
                                parameter: parameter.clone(),
                            },
                            Unit::Control,
                        ),
                    };
                    root.inputs.push(Input {
                        id: port.clone(),
                        name: port.clone(),
                        domain: Domain::Value { unit },
                    });
                    instance.drivers.insert(port.clone(), driver);
                    call.arguments
                        .insert(port.clone(), Argument::Input(port.clone()));
                }
                root.calls.push(call);
                if outputs.len() != record.bones.len() {
                    return Err(Status::error("INVALID_FUNCTION_STEP", &record.id));
                }
                for (o, target) in outputs.iter().zip(&record.bones) {
                    root.outputs.push(Export {
                        id: target.clone(),
                        call_id: "apply".into(),
                        output_id: o.port.clone(),
                    });
                    instance.applications.push(Application {
                        id: format!("{id}/{target}"),
                        output_id: target.clone(),
                        target: Target::Timeline {
                            channel: TimelineTarget::Scalar {
                                target: target.clone(),
                                channel: Channel::Bone(BoneChannel::Rotation),
                            },
                        },
                        control: None,
                        rotation_weight: Some(Argument::Constant {
                            unit: Unit::Weight,
                            value: o.weight,
                        }),
                    });
                }
                if graph
                    .functions
                    .insert(id.clone(), FunctionDef::Composite(root))
                    .is_some()
                    || graph.instances.insert(id.clone(), instance).is_some()
                {
                    return Err(Status::error("CONFLICTING_FUNCTION", id));
                }
                continue;
            }
            let Some(ConstraintSource::Solver(c)) = record.source() else {
                continue;
            };
            let id = &c.binding.instance_id;
            let leaf = format!("{id}/solver");
            let root = Composite {
                inputs: vec![],
                calls: vec![Call {
                    id: "solve".into(),
                    function_id: leaf.clone(),
                    ..Default::default()
                }],
                outputs: vec![Export {
                    id: "pose".into(),
                    call_id: "solve".into(),
                    output_id: "pose".into(),
                }],
            };
            let instance = Instance {
                function_id: id.clone(),
                drivers: Default::default(),
                applications: vec![c.application.clone()],
            };
            if graph
                .functions
                .insert(leaf, FunctionDef::RigSolver(c.definition.clone()))
                .is_some()
                || graph
                    .functions
                    .insert(id.clone(), FunctionDef::Composite(root))
                    .is_some()
                || graph.instances.insert(id.clone(), instance).is_some()
            {
                return Err(Status::error("CONFLICTING_FUNCTION", id));
            }
        }
        Ok(())
    }
}
