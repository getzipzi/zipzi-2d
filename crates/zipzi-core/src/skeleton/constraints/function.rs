//! Ordered, pure scalar calls. Read all sources from the incoming pose, check
//! every result, then publish the offsets and propagate the updated matrices.
use super::*;
use crate::function::{Arguments, FunctionProgram, ScalarPlan, Unit};
use std::{collections::HashSet, sync::Arc};

#[derive(Clone, Debug)]
pub(super) struct Step {
    program: Arc<FunctionProgram>,
    plan: Option<Arc<ScalarPlan>>,
    root: String,
    reads: BTreeMap<String, usize>,
    defaults: Arguments,
    dependencies: Vec<Vec<usize>>,
    weights: Vec<f32>,
}

impl Step {
    pub(super) fn bind(
        c: &RigConstraint,
        rig: &Skeleton,
        ids: &HashMap<&str, usize>,
        program: Arc<FunctionProgram>,
        doc: &impl crate::evaluation::EvaluationModel,
    ) -> Result<Self, Status> {
        let ConstraintKind::Function {
            inputs,
            outputs,
            after,
        } = &c.kind
        else {
            unreachable!()
        };
        let invalid = || Status::error("INVALID_FUNCTION_STEP", &c.id);
        if c.bones.is_empty()
            || c.bones.len() != outputs.len()
            || c.bones.len() > 4096
            || inputs.len() > 4096
            || !c.globals.is_empty()
            || !c.setup.is_empty()
            || c.legacy_spine_42
            || c.bones.iter().collect::<HashSet<_>>().len() != c.bones.len()
        {
            return Err(invalid());
        }
        if let Some(id) = after {
            if !rig
                .constraints
                .iter()
                .take_while(|s| s.id != c.id)
                .any(|s| &s.id == id)
            {
                return Err(Status::error(
                    "INVALID_CONSTRAINT_ORDER",
                    format!("{} must follow {id}", c.id),
                ));
            }
        }
        let owner = rig.bone_part(&c.bones[0]).ok_or_else(invalid)?;
        for bone in c
            .bones
            .iter()
            .map(String::as_str)
            .chain(inputs.values().filter_map(|v| match v {
                SolverSource::LocalRotation { bone } => Some(bone.as_str()),
                _ => None,
            }))
        {
            if rig.bone_part(bone) != Some(owner) {
                return Err(Status::error("FUNCTION_BONE_PART_MISMATCH", bone));
            }
        }
        program.check_solver_function(&c.target)?;
        let mut reads = BTreeMap::new();
        let mut defaults = Arguments::new();
        for (port, source) in inputs {
            match source {
                SolverSource::LocalRotation { bone } => {
                    reads.insert(port.clone(), *ids.get(bone.as_str()).ok_or_else(invalid)?);
                }
                SolverSource::Parameter { parameter } => {
                    defaults.insert(
                        parameter.clone(),
                        doc.control_domain(parameter)
                            .ok_or_else(invalid)?
                            .default_value,
                    );
                }
                SolverSource::Constant { .. } => {}
            }
        }
        let root = format!("rig/{}", c.id);
        let types = program
            .scalar_outputs(&root)
            .into_iter()
            .collect::<HashMap<_, _>>();
        let mut dependencies = Vec::new();
        for (bone, out) in c.bones.iter().zip(outputs) {
            if types.get(bone.as_str()) != Some(&Unit::Degrees)
                || !(0.0..=1.).contains(&out.weight)
                || program.requires_session(&root, bone)
            {
                return Err(invalid());
            }
            dependencies.push(
                program
                    .output_inputs(&root, bone)
                    .ok_or_else(invalid)?
                    .into_iter()
                    .filter_map(|key| reads.get(key).copied())
                    .collect(),
            );
        }
        let ports = c.bones.iter().map(String::as_str).collect::<Vec<_>>();
        let plan = ScalarPlan::compile(&program, &root, &ports, &[]).map(Arc::new);
        Ok(Self {
            program,
            plan,
            root,
            reads,
            defaults,
            dependencies,
            weights: outputs.iter().map(|o| o.weight).collect(),
        })
    }
    pub(super) fn bones(&self) -> impl Iterator<Item = usize> + '_ {
        self.reads.values().copied()
    }
    pub(super) fn enabled(&self, pos: usize, active: &[bool]) -> bool {
        self.weights[pos] != 0. && self.dependencies[pos].iter().all(|&i| active[i])
    }
    pub(super) fn apply(
        &self,
        c: &RigConstraint,
        bones: &[usize],
        s: &mut Pose<'_>,
        active: &[bool],
        trace: Option<&mut RigFunctionTrace>,
    ) -> Result<bool, Status> {
        let ConstraintKind::Function {
            inputs, outputs, ..
        } = &c.kind
        else {
            unreachable!()
        };
        let mut record = if let Some(t) = trace.as_ref() {
            if t.bone_count + outputs.len() + inputs.len() > 16384 || t.function_steps.len() >= 4096
            {
                return Err(Status::error("RESOURCE_LIMIT", "Too many solver ports"));
            }
            Some(FunctionStep {
                preceding_writes: t.writes.len(),
                constraint: c.id.clone(),
                position: t.position,
                definition: c.target.clone(),
                inputs: BTreeMap::new(),
                outputs: Vec::new(),
            })
        } else {
            None
        };
        let mut args = Arguments::new();
        for (port, source) in inputs {
            let value = match source {
                SolverSource::LocalRotation { .. } => {
                    let i = self.reads[port];
                    active[i].then_some(s.kinematics.locals[i].rotation)
                }
                SolverSource::Parameter { parameter } => Some(
                    s.driven
                        .and_then(|d| d.parameters.get(parameter))
                        .copied()
                        .unwrap_or(self.defaults[parameter]),
                ),
                SolverSource::Constant { value, .. } => Some(*value),
            };
            if let Some(t) = &mut record {
                t.inputs.insert(port.clone(), value);
            }
            // Exports that need an unavailable input are excluded below.
            if !matches!(source, SolverSource::Constant { .. }) {
                args.insert(port.clone(), value.unwrap_or(0.));
            }
        }
        let request = c
            .bones
            .iter()
            .enumerate()
            .filter(|(n, _)| active[bones[*n]] && self.enabled(*n, active))
            .map(|(_, id)| id.as_str())
            .collect::<Vec<_>>();
        // Do not evaluate outputs excluded by a skin or zero weight. A
        // disabled branch can contain a calculation invalid for this pose.
        let values = if let Some(plan) = self.plan.as_ref().filter(|_| request.len() == bones.len())
        {
            plan.sample(&self.program, &self.root, &args)?
        } else {
            let samples = if request.is_empty() {
                Default::default()
            } else {
                self.program.sample_outputs(&self.root, &args, &request)?
            };
            c.bones
                .iter()
                .map(|id| samples.get(id).and_then(|v| v.scalar()))
                .collect()
        };
        let mut writes = Vec::new();
        for (((&i, id), out), value) in bones.iter().zip(&c.bones).zip(outputs).zip(values) {
            let before = s.kinematics.locals[i].rotation;
            let mut after = before;
            if let Some(v) = value {
                after += v * out.weight;
                if !after.is_finite() {
                    return Err(Status::error("NON_FINITE", id));
                }
                writes.push((i, after));
            }
            if let Some(t) = &mut record {
                t.outputs.push(RotationWrite {
                    application: format!("{}/{id}", self.root),
                    bone: id.clone(),
                    port: out.port.clone(),
                    weight: out.weight,
                    before,
                    value,
                    after,
                });
            }
        }
        for &(i, v) in &writes {
            s.kinematics.locals[i].rotation = v;
        }
        for &(i, _) in &writes {
            s.kinematics.update(i);
            s.kinematics.descendants(i);
        }
        if let (Some(t), Some(record)) = (trace, record) {
            t.bone_count += outputs.len() + inputs.len();
            t.function_steps.push(record);
        }
        Ok(!writes.is_empty())
    }
}
