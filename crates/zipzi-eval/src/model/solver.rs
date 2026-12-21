//! Each output has its own dependency set so hiding one bone cannot disable
//! independent exports. Read the incoming pose once, then publish all writes.
use super::*;
use crate::function::{BoneWrite, Plan};
use zipzi_contract::function::{
    playback::{Script, Source, Statement},
    PropertyKey,
};

enum Input {
    Rotation(usize),
    Parameter(usize),
}
struct Export {
    plan: Plan,
    script: Script,
    bone: usize,
    required: Vec<usize>,
}
pub(super) struct Rotations {
    inputs: Vec<Input>,
    exports: Vec<Export>,
}

#[derive(Default)]
pub(super) struct Scratch {
    values: Vec<f32>,
    ports: Vec<Option<f32>>,
    selection: crate::grid::Selection,
    writes: Vec<BoneWrite>,
}

impl Rotations {
    pub fn bind(
        rig: &Skeleton,
        c: &RigConstraint,
        bones: &HashMap<String, usize>,
        controls: &mut ControlInput,
    ) -> Result<Self, Status> {
        constraints::validate_rotation_step(c, rig)?;
        let ConstraintKind::Function {
            inputs, outputs, ..
        } = &c.kind
        else {
            unreachable!()
        };
        let bad = || invalid(&c.id);
        let bone = |id: &str| bones.get(id).copied().ok_or_else(bad);
        let mut slots = HashMap::new();
        let mut sources = vec![];
        for (name, s) in inputs {
            let source = match s {
                SolverSource::LocalRotation { bone: id } => Input::Rotation(bone(id)?),
                SolverSource::Parameter { parameter } => Input::Parameter(
                    controls
                        .parameters
                        .iter()
                        .position(|p| p.id == *parameter)
                        .ok_or_else(bad)?,
                ),
                SolverSource::Constant { value, .. } if value.is_finite() => continue,
                _ => return Err(bad()),
            };
            slots.insert(name.clone(), sources.len());
            sources.push(source);
        }
        let mut exports = vec![];
        for (id, out) in c.bones.iter().zip(outputs) {
            let key = format!("rig/{}/{id}", c.id);
            let script = controls.functions.remove(&key).ok_or_else(bad)?;
            let Some((
                Statement::Write {
                    id: application,
                    target:
                        PropertyKey::Bone {
                            bone: target,
                            channel: BoneChannel::Rotation,
                        },
                    weight: Source::Constant(w),
                    mode: MixMode::Additive,
                    source,
                },
                reads,
            )) = script.statements.split_last()
            else {
                return Err(bad());
            };
            if application != &key || target != id || *w != out.weight {
                return Err(bad());
            }
            let mut required = vec![];
            let mut depend = |src: &Source| {
                match src {
                    Source::Parameter(name) => {
                        if let Input::Rotation(i) = sources[*slots.get(name).ok_or_else(bad)?] {
                            required.push(i)
                        }
                    }
                    Source::Time => return Err(bad()),
                    _ => {}
                }
                Ok(())
            };
            depend(source)?;
            for read in reads {
                let Statement::Read(p) = read else {
                    return Err(bad());
                };
                for src in &p.inputs {
                    depend(src)?;
                }
            }
            let plan = Plan::bind(&script, &slots, &rig.bones, &HashMap::new())?;
            let bone = bone(id)?;
            if out.weight != 0. {
                exports.push(Export {
                    plan,
                    script,
                    bone,
                    required,
                });
            }
        }
        Ok(Self {
            inputs: sources,
            exports,
        })
    }

    pub fn apply(
        &self,
        pose: &mut constraints::Pose<'_>,
        active: &[bool],
        params: &[f32],
        s: &mut Scratch,
    ) -> Result<(), Status> {
        s.values.clear();
        s.values.extend(self.inputs.iter().map(|v| match *v {
            Input::Rotation(i) => pose.locals[i].rotation,
            Input::Parameter(i) => params[i],
        }));
        s.writes.clear();
        for e in &self.exports {
            if active[e.bone] && e.required.iter().all(|&i| active[i]) {
                e.plan.execute(
                    &e.script,
                    0.,
                    1.,
                    &[],
                    &mut s.values,
                    None,
                    &mut s.ports,
                    &mut s.selection,
                    &mut s.writes,
                    &mut [],
                    &mut 1.,
                )?;
            }
        }
        for (i, _, v, w, _) in &mut s.writes {
            *v = pose.locals[*i].rotation + *v * *w;
            if !v.is_finite() {
                return Err(invalid("Nonfinite rotation"));
            }
        }
        for &(i, _, v, _, _) in &s.writes {
            pose.locals[i].rotation = v;
        }
        for &(i, ..) in &s.writes {
            pose.update(i);
            pose.descendants(i);
        }
        Ok(())
    }
}
