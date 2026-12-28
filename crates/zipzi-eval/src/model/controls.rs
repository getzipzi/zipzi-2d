//! Dense bindings for scalar motion and host input, absent on plain skeletons.
use super::*;
use crate::motion_controls::{self, ParameterSlot, Slots, Target};
use zipzi_contract::model::{
    BlendShapeBinding, BlendShapeConstraint, BlendShapeKeyTable, Glue, Offscreen, SceneBinding,
    Transform,
};
mod scene;
use crate::{
    motion::{sample_track, CompiledCurve},
    parameters::{mix, normalize, Components},
};
use std::collections::BTreeMap;
use zipzi_contract::{
    document::{
        ExpressionAsset, ExpressionBlend, ExpressionTarget, MeshAppearanceChannel, MotionCurve,
    },
    function::{PropertyKey, ScalarMapping},
    model::{Appearance, Parameter, Part},
};

#[derive(Clone, Default)]
pub struct ControlInput {
    pub transforms: Vec<Transform>,
    pub scene_bindings: Vec<SceneBinding>,
    pub glue: Vec<Glue>,
    pub offscreens: Vec<Offscreen>,
    pub blends: Vec<BlendShapeBinding>,
    pub blend_constraints: BTreeMap<String, BlendShapeConstraint>,
    pub blend_tables: BTreeMap<String, BlendShapeKeyTable>,
    pub group_parts: Vec<String>,

    pub functions: BTreeMap<String, zipzi_contract::function::playback::Script>,
    pub expression_curves: BTreeMap<String, zipzi_contract::function::playback::Operator>,

    pub bindings: Vec<zipzi_contract::model::MeshBinding>,
    pub physics: Option<crate::particles::ExecutablePhysics>,
    pub pose: Vec<zipzi_contract::document::PoseGroup>,
    pub pose_fade: f32,
    pub blink_timing: Option<zipzi_contract::function::AutoEyeBlinkDef>,
    pub blink_members: Vec<String>,
    pub breath: Vec<String>,
    pub breath_preset: Option<zipzi_contract::function::BreathDef>,

    pub parameters: Vec<Parameter>,
    pub parts: Vec<Part>,
    pub expressions: Vec<ExpressionAsset>,
    pub blink: Vec<String>,
    pub lip: Vec<String>,
    pub part_parameters: BTreeMap<String, String>,
}
struct Grid {
    mesh: usize,
    axes: Vec<(usize, Vec<f32>, f32)>,
}
pub(super) struct ControlPlan {
    surfaces: crate::surface::Surfaces,
    physics_slots: Vec<PhysicsSlots>,
    scene: scene::Scene,
    grids: Vec<Grid>,
    pub dynamic_order: bool,
    pub character_colors: bool,
    character_locals: Vec<usize>,
    pub input: ControlInput,
    calls: HashMap<String, crate::function::Plan>,
    blink_members: Vec<usize>,
    breath: Vec<usize>,
    pose_defaults: Vec<(usize, f32)>,
    part_chain: Vec<Vec<usize>>,
    parts: HashMap<String, usize>,
    meshes: HashMap<String, usize>,
    parameters: HashMap<String, usize>,
    part_controls: Vec<Option<usize>>,
    effects: [Vec<usize>; 2],
    expressions: Vec<Expression>,
}
struct Expression {
    entries: Vec<(usize, ExpressionBlend, Contribution)>,
    links: Option<(
        crate::function::Plan,
        zipzi_contract::function::playback::Script,
    )>,
}
enum Contribution {
    Fixed(f32),
    Curve(CompiledCurve, bool),
    Port(usize),
}
pub(super) struct Curve {
    curve: CompiledCurve,
    target: Target<usize>,
}
#[derive(Clone, Copy)]
pub(super) struct LayerPolicy {
    pub fade: crate::mixing::Envelope,
    pub looping: bool,
    pub attachments: f32,
}
#[derive(Default, Clone)]
pub(super) struct Inputs {
    pub interactive: Option<u32>,
    pub fades: Vec<LayerPolicy>,
    pub overrides: Vec<(usize, f32)>,
    pub parts: HashMap<usize, f32>,
    pub expressions: crate::executor::Weights,
    pub effects: [Option<f32>; 2],
}
#[derive(Clone, Default)]
pub(super) struct Values {
    pub writes: Option<Box<Writes>>,
    pub scene: scene::Frame,
    pub parameters: Vec<f32>,
    motion: crate::function::RigWrites,
    pub layer_calls: Vec<calls::Writes>,
    pub character: crate::function::RigWrites,
    bone_bases: Vec<BoneLocal>,
    ports: Vec<Option<f32>>,
    port_selection: crate::grid::Selection,
    pub meshes: Vec<Appearance>,
    pub positions: Vec<Vec<Vec2>>,
    pub orders: Vec<Option<i32>>,
    selection: crate::grid::Selection,
    pub(super) parts: Vec<f32>,
    pub(super) model: f32,
    components: Vec<Option<Components>>,
}
fn index<'a>(ids: impl Iterator<Item = &'a String>) -> Result<HashMap<String, usize>, Status> {
    let mut map = HashMap::new();
    for (i, id) in ids.enumerate() {
        if id.is_empty() || map.insert(id.clone(), i).is_some() {
            return Err(invalid(id));
        }
    }
    Ok(map)
}
fn find(map: &HashMap<String, usize>, id: &str) -> Result<usize, Status> {
    map.get(id).copied().ok_or_else(|| invalid(id))
}
impl ControlInput {
    pub fn needs_geometry(&self) -> bool {
        use zipzi_contract::function::playback::Statement;
        self.functions.values().any(|script| {
            script
                .statements
                .iter()
                .any(|s| matches!(s, Statement::Sample { .. }))
        })
    }
}
impl Expression {
    fn bind(
        e: &ExpressionAsset,
        script: Option<zipzi_contract::function::playback::Script>,
        curves: &BTreeMap<String, zipzi_contract::function::playback::Operator>,
        prior: Option<&Expression>,
        parameters: &HashMap<String, usize>,
    ) -> Result<Self, Status> {
        use zipzi_contract::function::playback::{Source, Statement};
        // Read every link against the pre-expression parameter snapshot. Keep
        // raw port values until the expression manager has mixed the queue.
        let mut ports = HashMap::new();
        let links = if let Some(mut script) = script {
            let mut reads = vec![];
            let mut slots = HashMap::new();
            for stmt in script.statements.drain(..) {
                match stmt {
                    Statement::Read(p) => {
                        slots.insert(p.id.clone(), reads.len());
                        reads.push(Statement::Read(p));
                    }
                    Statement::Write {
                        id,
                        source: Source::Output(src),
                        target: PropertyKey::Parameter { parameter },
                        mode: MixMode::Override,
                        weight: Source::Constant(1.),
                    } => {
                        let slot = *slots.get(&src).ok_or_else(|| invalid(&src))?;
                        if ports.insert(id.clone(), (parameter, slot)).is_some() {
                            return Err(invalid(id));
                        }
                    }
                    _ => return Err(invalid(&e.id)),
                }
            }
            script.statements = reads;
            let old = prior
                .and_then(|v| v.links.as_ref())
                .map(|(plan, s)| (s, plan));
            let plan = crate::function::Plan::bind_reusing(
                &script,
                parameters,
                &HashMap::new(),
                &HashMap::new(),
                None,
                old,
            )?;
            Some((plan, script))
        } else {
            None
        };
        let mut entries = vec![];
        for row in &e.entries {
            if !row.value.is_finite() {
                return Err(invalid(&row.id));
            }
            if let ExpressionTarget::Resolved { parameter_id } = &row.target {
                entries.push((
                    find(parameters, parameter_id)?,
                    row.blend.unwrap_or(ExpressionBlend::Add),
                    match (ports.remove(&row.id), curves.get(&row.id)) {
                        (Some((target, i)), None) if target == *parameter_id => {
                            Contribution::Port(i)
                        }
                        (None, None) => Contribution::Fixed(row.value),
                        (
                            None,
                            Some(zipzi_contract::function::playback::Operator::Curve {
                                before_first: zipzi_contract::function::BeforeFirst::Evaluate,
                                initial,
                                segments,
                                fps,
                                restricted,
                            }),
                        ) if *fps > 0.
                            && fps.is_finite()
                            && initial.value.is_finite()
                            && segments.iter().all(|s| {
                                s.frame_step.normalized().is_some()
                                    && !matches!(s.curve, MotionCurve::Sampled { .. })
                            }) =>
                        {
                            Contribution::Curve(
                                CompiledCurve::compile(initial.point(), segments, *fps),
                                *restricted,
                            )
                        }
                        _ => return Err(invalid(&row.id)),
                    },
                ));
            }
        }

        if !ports.is_empty() {
            return Err(invalid(&e.id));
        }
        Ok(Self { entries, links })
    }
}

impl ControlPlan {
    pub fn prepare(
        mut input: ControlInput,
        geometry: &[MeshInput],
        motions: &[MotionInput],
        topology: &Topology,
        rig: &Skeleton,
        solver_outputs: impl Iterator<Item = usize>,
        groups: &[Vec<DrawingItem>],
        targets: Option<&GeometryTargets>,
        prior: Option<&Self>,
    ) -> Result<Option<Box<Self>>, Status> {
        if !input.pose_fade.is_finite()
            || input.pose_fade < 0.
            || input.blink_timing.is_some_and(|v| !v.valid())
            || input.breath_preset.is_some_and(|v| !v.valid())
        {
            return Err(invalid("Invalid control timing"));
        }
        let surfaces = crate::surface::Surfaces::prepare(rig, solver_outputs, |id| {
            input
                .transforms
                .get(*topology.tree.geometry().warp_indices().get(id)?)
        })?;
        if input.transforms.is_empty()
            && !rig.bones.iter().any(|b| {
                !b.enabled || b.part_visibility || b.setup.appearance != Appearance::default()
            })
            && !geometry
                .iter()
                .any(|m| m.mesh.skinning.is_some() && m.mesh.parent_id.is_some())
            && !motions.iter().any(|m| {
                m.channels
                    .scalars
                    .iter()
                    .any(|s| matches!(s.channel, Channel::Bone(c) if c.appearance().is_some()))
            })
            && input.scene_bindings.is_empty()
            && input.glue.is_empty()
            && input.offscreens.is_empty()
            && input.blends.is_empty()
            && input.functions.is_empty()
            && input.expression_curves.is_empty()
            && input.bindings.is_empty()
            && input.pose.is_empty()
            && input.physics.is_none()
            && input.blink.is_empty()
            && input.lip.is_empty()
            && input.blink_members.is_empty()
            && input.breath.is_empty()
            && input.part_parameters.is_empty()
            && input.parameters.is_empty()
            && input.expressions.is_empty()
            && input.parts.is_empty()
            && motions
                .iter()
                .all(|m| m.scalar_tracks.is_empty() && m.channels.warps.is_empty())
        {
            return Ok(None);
        }
        let bones = topology.tree.indices();
        let parts = index(input.parts.iter().map(|v| &v.id))?;
        let parameters = index(input.parameters.iter().map(|v| &v.id))?;
        let meshes = index(geometry.iter().map(|v| &v.mesh.id))?;
        index(input.expressions.iter().map(|v| &v.id))?;
        for v in &input.parameters {
            if !(v.minimum..=v.maximum).contains(&v.default_value)
                || v.minimum == v.maximum
                || !(v.maximum - v.minimum).is_finite()
            {
                return Err(invalid(&v.id));
            }
        }
        let previous = prior
            .map(|old| {
                old.input
                    .expressions
                    .iter()
                    .zip(&old.expressions)
                    .map(|(e, plan)| (&e.id, plan))
                    .collect::<HashMap<_, _>>()
            })
            .unwrap_or_default();
        let mut expressions = vec![];
        for e in &input.expressions {
            let script = input.functions.remove(&format!("expression/{}", e.id));
            expressions.push(Expression::bind(
                e,
                script,
                &input.expression_curves,
                previous.get(&e.id).copied(),
                &parameters,
            )?);
        }
        let mut calls = HashMap::new();
        for (id, script) in &input.functions {
            if id != "character" && !motions.iter().any(|v| v.id == *id) {
                return Err(invalid(id));
            }
            calls.insert(
                id.clone(),
                crate::function::Plan::bind_reusing(
                    script,
                    &parameters,
                    bones,
                    &meshes,
                    Some(&calls::Bindings {
                        character: id == "character",
                        parts: &parts,
                        input: &input,
                        targets,
                        topology,
                        rig,
                        geometry,
                        groups,
                        meshes: &meshes,
                    }),
                    prior.and_then(|old| Some((old.input.functions.get(id)?, old.calls.get(id)?))),
                )?,
            );
        }
        let mut grids = Vec::new();
        let mut bound = HashSet::new();
        let scene = scene::Scene::prepare(
            &input,
            geometry,
            topology,
            rig,
            &parameters,
            &meshes,
            &parts,
            motions,
        )?;
        let mut dynamic_order = !input.blends.is_empty() || !input.scene_bindings.is_empty();
        for binding in &input.bindings {
            let mesh = find(&meshes, &binding.mesh_id)?;
            if !bound.insert(mesh) {
                return Err(invalid(&binding.id));
            }
            let (axes, count) = scene::axes(&input, &parameters, &binding.axes)?;
            if axes.is_empty() {
                grids.push(Grid { mesh, axes });
                continue;
            }
            let cols = &binding.columns;
            if cols.lengths().any(|n| n != count)
                || cols.positions.iter().flat_map(|v| v.iter()).any(|v| {
                    v.len() != geometry[mesh].mesh.vertex_ids.len()
                        || !crate::geometry::validate_positions(v).is_ok()
                })
                || cols
                    .components
                    .iter()
                    .flatten()
                    .flat_map(|v| v.iter())
                    .any(|x| !x.is_finite())
                || cols
                    .order
                    .iter()
                    .flat_map(|v| v.iter())
                    .flatten()
                    .any(|x| !x.is_finite())
            {
                return Err(invalid(&binding.id));
            }
            dynamic_order |= cols.order.is_some();
            grids.push(Grid { mesh, axes });
        }
        let mut part_controls = vec![None; parts.len()];
        for (part, p) in &input.part_parameters {
            part_controls[find(&parts, part)?] = Some(find(&parameters, p)?)
        }
        let indices = |ids: &[String]| {
            ids.iter()
                .map(|id| find(&parameters, id))
                .collect::<Result<Vec<_>, Status>>()
        };
        let blink_members = indices(&input.blink_members)?;
        let breath = indices(&input.breath)?;
        let mut physics_slots = vec![];
        if let Some(asset) = &input.physics {
            if asset
                .data
                .meta
                .fps
                .is_some_and(|v| !(0. ..=1000.).contains(&v))
            {
                return Err(invalid("Invalid physics FPS"));
            }
            for id in asset.parameter_bindings.values() {
                find(&parameters, id)?;
            }
            let slot = |id: &str| asset.parameter_bindings.get(id).map(|key| parameters[key]);
            for s in &asset.data.settings {
                physics_slots.push(PhysicsSlots {
                    inputs: s.inputs.iter().map(|v| slot(&v.source.id)).collect(),
                    outputs: s.outputs.iter().map(|v| slot(&v.destination.id)).collect(),
                });
                if s.vertices.is_empty()
                    || s.vertices.iter().any(|v| {
                        ![
                            v.mobility,
                            v.delay,
                            v.acceleration,
                            v.radius,
                            v.position.x,
                            v.position.y,
                        ]
                        .iter()
                        .all(|v| v.is_finite())
                    })
                    || s.outputs.iter().any(|v| {
                        v.vertex_index >= s.vertices.len()
                            || !v.scale.is_finite()
                            || !v.weight.is_finite()
                    })
                    || s.inputs.iter().any(|v| !v.weight.is_finite())
                {
                    return Err(invalid(&s.id));
                }
            }
        }
        let mut pose_defaults = vec![];
        for g in &input.pose {
            for (i, e) in g.entries.iter().enumerate() {
                let part = |r: &zipzi_contract::document::PosePartRef| match r {
                    zipzi_contract::document::PosePartRef::Resolved { part_id } => {
                        find(&parts, part_id)
                    }
                    _ => Err(invalid(&g.id)),
                };
                pose_defaults.push((part(&e.part)?, if i == 0 { 1. } else { 0. }));
                for link in e.links.iter().flatten() {
                    pose_defaults.push((part(&link.target)?, 1.));
                }
            }
        }
        let mut part_chain = vec![];
        let mut budget = 2_000_000usize;
        for m in geometry {
            let mut chain = vec![];
            let mut id = &m.mesh.part_id;
            while !id.is_empty() {
                let i = find(&parts, id)?;
                if chain.len() >= parts.len() || budget == 0 {
                    return Err(invalid("Invalid or excessive part hierarchy"));
                }
                budget -= 1;
                chain.push(i);
                id = &input.parts[i].parent_id;
            }
            part_chain.push(chain);
        }
        let mut effects = [vec![], vec![]];
        for (dst, ids) in effects.iter_mut().zip([&input.blink, &input.lip]) {
            if ids.len() > zipzi_contract::document::MOTION_EFFECT_MEMBER_LIMIT {
                return Err(invalid("Effect group exceeds the motion member limit"));
            }
            for id in ids {
                dst.push(find(&parameters, id)?);
            }
        }
        // Character offsets use the interpolated grid pose as their base.
        // Bind each write to that local slot, appending setup-only bones once.
        let mut character_locals = Vec::new();
        if let Some(character) = calls.get_mut("character") {
            let mut slots = HashMap::new();
            character.map_bone_targets(|i| {
                *slots.entry(i).or_insert_with(|| {
                    scene
                        .bases
                        .iter()
                        .position(|&(j, _)| j == i)
                        .unwrap_or_else(|| {
                            character_locals.push(i);
                            scene.bases.len() + character_locals.len() - 1
                        })
                })
            });
        }
        let character_colors = input.functions.get("character").is_some_and(|script| {
            script.statements.iter().any(|s| {
                matches!(
                    s,
                    zipzi_contract::function::playback::Statement::Write {
                        target: PropertyKey::SlotColor { .. },
                        ..
                    }
                )
            })
        });
        Ok(Some(Box::new(Self {
            surfaces,
            physics_slots,
            character_colors,
            character_locals,
            input,
            calls,
            scene,
            parts,
            dynamic_order,
            grids,
            part_controls,
            blink_members,
            breath,
            pose_defaults,
            meshes,
            parameters,
            effects,
            expressions,
            part_chain,
        })))
    }
    pub fn bind(&self, m: &MotionInput) -> Result<Vec<Curve>, Status> {
        m.scalar_tracks
            .iter()
            .map(|t| {
                let mut previous = t.initial.time;
                if !previous.is_finite() || !t.initial.value.is_finite() {
                    return Err(invalid(&t.id));
                }
                for seg in t.segments.iter() {
                    if !seg.end.time.is_finite()
                        || seg.end.time <= previous
                        || !seg.end.value.is_finite()
                        || seg.frame_step.normalized().is_none()
                        || matches!(seg.curve, MotionCurve::Sampled { .. })
                    {
                        return Err(invalid(&t.id));
                    }
                    if let MotionCurve::Bezier {
                        control1, control2, ..
                    } = seg.curve
                    {
                        if [control1, control2]
                            .iter()
                            .any(|v| !v.time.is_finite() || !v.value.is_finite())
                        {
                            return Err(invalid(&t.id));
                        }
                    }
                    previous = seg.end.time;
                }
                let target = match t.target.property() {
                    Some(key) => match Target::property(key).ok_or_else(|| {
                        unsupported(format!("motion {} track {} {:?}", m.id, t.id, t.target))
                    })? {
                        Target::Parameter(id) => Target::Parameter(find(&self.parameters, id)?),
                        Target::Part(id) => Target::Part(find(&self.parts, id)?),
                        Target::Mesh(id, ch) => Target::Mesh(find(&self.meshes, id)?, ch),
                        Target::Opacity => Target::Opacity,
                        Target::Scene => Target::Scene,
                        Target::Effect(_) | Target::Virtual => unreachable!(),
                    },
                    None => t
                        .target
                        .model_channel()
                        .map_or(Target::Virtual, Target::model),
                };
                Ok(Curve {
                    curve: CompiledCurve::from_track(t, m.fps),
                    target,
                })
            })
            .collect()
    }
    /// Run nested motion calls at the slider coordinate. A slider reads
    /// skeletal exports only and does not own a clock or an event cursor.
    pub fn slider_outputs<'a>(
        &self,
        motion: &MotionPlan,
        time: f32,
        values: &'a mut Values,
        mask: &[bool],
    ) -> Result<&'a calls::Writes, Status> {
        let plan = &self.calls[motion.id()];
        values.motion.clear();
        plan.execute(
            &self.input.functions[motion.id()],
            time,
            1.,
            &self.input.parameters,
            &mut values.parameters,
            None,
            &mut values.ports,
            &mut values.port_selection,
            &mut values.motion,
            &mut [],
            &mut 1.,
            Some(mask),
        )?;
        Ok(&values.motion.steps)
    }
    pub fn parameter(&self, id: &str) -> Result<usize, Status> {
        find(&self.parameters, id)
    }
    pub fn motion_calls(
        &self,
        id: &str,
    ) -> Option<(
        &zipzi_contract::function::playback::Script,
        &crate::function::Plan,
    )> {
        Some((self.input.functions.get(id)?, self.calls.get(id)?))
    }
    pub fn has_linked_expressions(&self) -> bool {
        self.expressions.iter().any(|e| e.links.is_some())
    }
    pub fn expression_plan(&self, id: &str) -> Option<&crate::function::Plan> {
        Some(
            &self.expressions[self.expression(id).ok()?]
                .links
                .as_ref()?
                .0,
        )
    }
    pub fn expression(&self, id: &str) -> Result<usize, Status> {
        self.input
            .expressions
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| invalid(id))
    }
}

#[derive(Clone, Default)]
pub(super) struct History {
    pub editing: bool,
    baseline: Vec<f32>,
    // Virtual PartOpacity inputs persist like the parameter baseline, even
    // while motion field capture is disabled or their layer has ended.
    virtual_parts: BTreeMap<usize, f32>,
    pub pending_inputs: Vec<(usize, Option<f32>)>,
    time: f64,
    blink: Option<crate::parameters::AutoEyeBlink>,
    solver: Option<crate::particles::System<Vec<f32>>>,
    opacities: BTreeMap<String, f32>,
}
struct PhysicsSlots {
    inputs: Vec<Option<usize>>,
    outputs: Vec<Option<usize>>,
}
impl crate::particles::Bindings for ControlPlan {
    type Values = Vec<f32>;
    fn input(
        &self,
        _: &crate::particles::ExecutablePhysics,
        (group, index): (usize, usize),
        values: &Self::Values,
    ) -> (Option<&Parameter>, Option<f32>) {
        let slot = self.physics_slots[group].inputs[index];
        (
            slot.map(|i| &self.input.parameters[i]),
            slot.map(|i| values[i]),
        )
    }
    fn output<'a>(
        &self,
        _: &crate::particles::ExecutablePhysics,
        (group, index): (usize, usize),
        values: &'a mut Self::Values,
    ) -> Option<(&Parameter, &'a mut f32)> {
        let slot = self.physics_slots[group].outputs[index]?;
        Some((&self.input.parameters[slot], &mut values[slot]))
    }
    fn interpolate(
        values: &Self::Values,
        previous: &mut Self::Values,
        current: &mut Self::Values,
        weight: f32,
    ) {
        for ((old, target), &value) in previous.iter_mut().zip(current).zip(values) {
            *old = *old * (1. - weight) + value * weight;
            *target = *old;
        }
    }
}
#[derive(Clone, Default)]
pub(super) struct Writes {
    pub before_character: Vec<f32>,
    pub meshes: Vec<(usize, MeshAppearanceChannel, f32)>,
    pub parts: Vec<(usize, f32)>,
}
struct DenseSlots<'a> {
    writes: Option<&'a mut Writes>,
    c: &'a ControlPlan,
    parameters: &'a mut [f32],
    parts: &'a mut [f32],
    history: Option<&'a mut History>,
    meshes: &'a mut [Appearance],
    setup: &'a [Geometry],
}
impl Slots<usize> for DenseSlots<'_> {
    fn parameter(&mut self, i: usize) -> ParameterSlot<'_> {
        ParameterSlot {
            parameter: &self.c.input.parameters[i],
            current: &mut self.parameters[i],
            baseline: self.history.as_deref_mut().map(|h| &mut h.baseline[i]),
        }
    }
    fn part_parameter(&self, i: usize) -> Option<usize> {
        self.c.part_controls[i]
    }
    fn set_part(&mut self, i: usize, value: f32) -> Option<f32> {
        if let Some(h) = &mut self.history {
            h.virtual_parts.insert(i, value);
        } else if let Some(w) = &mut self.writes {
            w.parts.push((i, value));
        }
        Some(std::mem::replace(&mut self.parts[i], value))
    }
    fn mesh_offset(&mut self, i: usize, ch: MeshAppearanceChannel, value: f32) {
        if let Some(w) = &mut self.writes {
            w.meshes.push((i, ch, value));
        }
    }
    fn mesh(&mut self, i: usize, ch: MeshAppearanceChannel) -> (&mut f32, f32) {
        (
            ch.get_mut(&mut self.meshes[i]),
            ch.get(self.setup[i].appearance),
        )
    }
}
impl Values {
    pub fn evaluate(
        &mut self,
        p: &Program,
        c: &ControlPlan,
        inputs: &Inputs,
        layers: &[Layer],
        history: Option<(f64, bool, &mut History)>,
    ) -> Result<(), Status> {
        if let Some(w) = &mut self.writes {
            w.before_character.clear();
            w.parts.clear();
            w.meshes.clear();
        }
        self.scene.changes.clear();
        self.motion.clear();
        for layer in &mut self.layer_calls {
            layer.clear();
        }
        self.character.clear();
        self.parameters.clear();
        self.parameters
            .extend(c.input.parameters.iter().map(|v| v.default_value));
        self.parts.clear();
        self.parts.resize(c.input.parts.len(), 1.);
        for &(i, value) in &c.pose_defaults {
            if let Some(j) = c.part_controls[i] {
                self.parameters[j] = value;
            } else {
                self.parts[i] = value;
            }
        }
        let (clock, display, mut state) = match history {
            Some((time, display, h)) => (time, display, Some(h)),
            None => (0., false, None),
        };
        let dt = state
            .as_ref()
            .map_or(0., |s| (clock as f32 - s.time as f32).max(0.));
        use crate::executor::Stage;
        crate::executor::controls(|stage| {
            match stage {
                Stage::Motions => self.motions(p, c, inputs, layers, state.as_deref_mut(), dt)?,
                Stage::Overrides => {
                    for &(i, v) in &inputs.overrides {
                        self.parameters[i] = v;
                    }
                }
                Stage::Expressions => {
                    self.expressions(c, inputs, layers, state.is_some().then_some(clock))?
                }
                Stage::Breath => {
                    if inputs.interactive.is_some() && !c.breath.is_empty() {
                        let delta = c
                            .input
                            .breath_preset
                            .unwrap_or(zipzi_contract::function::BreathDef::STANDARD)
                            .sample(clock as f32);
                        for &i in &c.breath {
                            self.parameters[i] += delta;
                        }
                    }
                }
                Stage::Character => self.character(c, clock)?,
                Stage::Physics => self.physics(c, state.as_deref_mut(), clock, display, dt)?,
                Stage::Pose => self.pose(c, state.as_deref_mut(), dt)?,
            }
            Ok::<_, Status>(())
        })?;
        if c.dynamic_order {
            self.orders.clear();
            self.orders.resize(p.meshes.len(), None);
        }
        for positions in &mut self.positions {
            positions.clear();
        }
        if !c.grids.is_empty() {
            self.positions.resize_with(p.meshes.len(), Vec::new);
            if c.dynamic_order {
                self.orders.resize(p.meshes.len(), None);
            }
            for (grid, binding) in c.grids.iter().zip(&c.input.bindings) {
                if grid.axes.is_empty() {
                    continue;
                }
                let i = grid.mesh;
                let cols = &binding.columns;
                let sel = &mut self.selection;
                crate::grid::select_grid(
                    grid.axes
                        .iter()
                        .map(|(slot, keys, eps)| (keys.as_slice(), self.parameters[*slot], *eps)),
                    sel,
                );
                if !sel.enabled {
                    self.meshes[i].opacity = 0.;
                    continue;
                }
                if let Some(rows) = &cols.positions {
                    crate::grid::blend_positions(
                        sel,
                        |j| rows[j].as_slice(),
                        &mut self.positions[i],
                    )?;
                }
                let g = &p.meshes[i];
                let mut appearance =
                    crate::grid::blend_appearance(sel, |j| cols.appearance(j, g.appearance));
                for ch in MeshAppearanceChannel::ALL {
                    let offset = ch.get(self.meshes[i]) - ch.get(g.appearance);
                    let value = ch.get(appearance) + offset;
                    ch.set(&mut appearance, value);
                }
                self.meshes[i] = appearance;
                if let Some(order) = &cols.order {
                    let base = g.data.mesh.draw_order.unwrap_or(i as f32);
                    let value = sel
                        .indices
                        .iter()
                        .zip(&sel.weights)
                        .map(|(&j, w)| order[j].unwrap_or(base) * w)
                        .sum();
                    self.orders[i] = Some(crate::grid::sampled_order(value));
                }
            }
        }
        self.scene.sample(
            c,
            p,
            &self.parameters,
            &mut self.positions,
            &mut self.meshes,
            &mut self.orders,
        )?;
        if !self.character.bones.is_empty() {
            self.scene.locals.extend(
                c.character_locals
                    .iter()
                    .map(|&i| (i, p.topology.tree.setup()[i])),
            );
            self.bone_bases.clear();
            self.bone_bases
                .extend(self.scene.locals.iter().map(|&(_, local)| local));
        }
        for &(slot, ch, value, weight, mode) in &self.character.bones {
            if weight == 0. {
                continue;
            }
            let local = &mut self.scene.locals[slot].1;
            let base = self.bone_bases[slot];
            let next = crate::function::character_bone(
                ch,
                ch.value(base),
                ch.value(*local),
                value,
                weight,
                mode,
            );
            if !next.is_finite() {
                return Err(invalid("Nonfinite character bone"));
            }
            ch.set(local, next);
        }
        for &(slot, _, _, weight, _) in &self.character.bones {
            if weight > 0. {
                let (i, local) = &mut self.scene.locals[slot];
                crate::shape::finish_direct(&p.rig.bones[*i], local);
            }
        }
        for (i, value) in self.parts.iter_mut().enumerate() {
            if let Some(v) = inputs.parts.get(&i) {
                *value = *v;
            } else if let Some(v) = state
                .as_ref()
                .and_then(|h| h.opacities.get(&c.input.parts[i].id))
            {
                *value = *v;
            } else if let Some(j) = c.part_controls[i] {
                *value = self.parameters[j];
            } else if let Some(v) = state.as_ref().and_then(|h| h.virtual_parts.get(&i)) {
                *value = *v;
            }
        }
        for (i, attr) in self.meshes.iter_mut().enumerate() {
            for &part in &c.part_chain[i] {
                attr.opacity *= inputs
                    .parts
                    .get(&part)
                    .or_else(|| {
                        state
                            .as_ref()
                            .and_then(|h| h.opacities.get(&c.input.parts[part].id))
                    })
                    .copied()
                    .unwrap_or(1.);
            }
            attr.opacity *= self.model;
            if !attr.opacity.is_finite() {
                return Err(invalid("Nonfinite opacity"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod reuse;

impl Values {
    fn motions(
        &mut self,
        p: &Program,
        c: &ControlPlan,
        inputs: &Inputs,
        layers: &[Layer],
        mut state: Option<&mut History>,
        dt: f32,
    ) -> Result<(), Status> {
        if let Some(h) = state.as_deref_mut().filter(|h| !h.editing) {
            if h.baseline.is_empty() {
                h.baseline.clone_from(&self.parameters);
            } else {
                self.parameters.copy_from_slice(&h.baseline);
            }
            for (&i, &value) in &h.virtual_parts {
                self.parts[i] = value;
            }
            if let Some(seed) = inputs.interactive {
                h.blink.get_or_insert_with(|| {
                    crate::parameters::AutoEyeBlink::new(
                        seed,
                        c.input
                            .blink_timing
                            .unwrap_or(zipzi_contract::function::AutoEyeBlinkDef::STANDARD),
                    )
                });
            }
            for (i, value) in h.pending_inputs.drain(..) {
                let parameter = &c.input.parameters[i];
                let base = crate::executor::input(parameter, value, h.blink.as_mut());
                self.parameters[i] = base;
                h.baseline[i] = base;
            }
        }
        self.meshes.clear();
        self.meshes.extend(p.meshes.iter().map(|v| v.appearance));
        self.model = 1.;
        let mut host_effects = inputs.effects;
        for (layer, l) in layers.iter().enumerate() {
            let plan = &p.motions[l.motion.index];
            let m = &plan.input;
            if let Some(code) = c.calls.get(&m.id) {
                if self.layer_calls.len() <= layer {
                    self.layer_calls.resize_with(layer + 1, Default::default);
                }
                std::mem::swap(&mut self.layer_calls[layer], &mut self.motion.steps);
                let mut ports = std::mem::take(&mut self.motion.steps.ports);
                self.motion.steps.motion = Some(l.motion.index);
                code.execute(
                    &c.input.functions[&m.id],
                    l.time,
                    l.weight,
                    &c.input.parameters,
                    &mut self.parameters,
                    Some(l.mode),
                    &mut ports,
                    &mut self.port_selection,
                    &mut self.motion,
                    &mut self.meshes,
                    &mut self.model,
                    None,
                )?;
                self.motion.steps.ports = ports;
                std::mem::swap(&mut self.layer_calls[layer], &mut self.motion.steps);
            }
            use motion_controls::{Input, Source};
            use zipzi_contract::function::playback::{Statement, Track};
            let calls = self.layer_calls.get(layer);
            for (id, track) in &m.channels.warps {
                motion_controls::warp(
                    &mut self.scene.changes,
                    id,
                    &track.keys,
                    l.time,
                    l.weight,
                    l.mode,
                );
            }
            for &(step, time) in calls.into_iter().flat_map(|v| &v.warps) {
                let Statement::Sample { track, .. } = &c.input.functions[&m.id].statements[step]
                else {
                    unreachable!()
                };
                let Track::Warp { deformer, keys } = track.as_ref() else {
                    unreachable!()
                };
                motion_controls::warp(
                    &mut self.scene.changes,
                    deformer,
                    keys,
                    time,
                    l.weight,
                    l.mode,
                );
            }
            let direct = m
                .scalar_tracks
                .iter()
                .zip(&plan.curves)
                .filter_map(|(t, b)| {
                    if l.time < t.initial.time
                        && t.before_first == zipzi_contract::function::BeforeFirst::Inactive
                    {
                        return None;
                    }
                    Some(Input {
                        target: b.target,
                        record: t.id.as_str(),
                        property: t.target.property(),
                        source: Source::Track((t, b)),
                    })
                });
            let linked =
                calls
                    .into_iter()
                    .flat_map(|v| &v.controls)
                    .map(|&(step, target, v, w)| {
                        let (record, property) = match &c.input.functions[&m.id].statements[step] {
                            Statement::Write {
                                id, target: key, ..
                            } => (id.as_str(), Some(key)),
                            Statement::Effect { id, .. } => (id.as_str(), None),
                            _ => unreachable!(),
                        };
                        Input {
                            target,
                            record,
                            property,
                            source: Source::Linked(v, w),
                        }
                    });
            let mut slots = DenseSlots {
                writes: self.writes.as_deref_mut(),
                c,
                parameters: &mut self.parameters,
                parts: &mut self.parts,
                meshes: &mut self.meshes,
                setup: &p.meshes,
                history: state.as_deref_mut().filter(|h| !h.editing),
            };
            let model = motion_controls::apply(
                direct.chain(linked),
                |(t, b)| {
                    let weight = inputs
                        .fades
                        .get(layer)
                        .map_or(l.weight, |policy| policy.fade.track(t, l.weight));
                    (
                        sample_track(
                            t,
                            &b.curve,
                            l.time,
                            inputs.fades.get(layer).map_or(m.looping, |f| f.looping),
                            m.duration,
                            m.fps,
                            m.restricted,
                        ),
                        weight,
                    )
                },
                |i| c.effects[i].iter().map(|&id| (id, "")),
                l.mode,
                l.weight,
                &mut slots,
                &mut self.scene.changes,
                |_| {},
            )?;
            if let Some(opacity) = model.opacity {
                self.model = opacity;
            }
            for (active, host) in model.effects.iter().zip(&mut host_effects) {
                if active.is_some() {
                    *host = None;
                }
            }
        }
        if let (Some(w), Some(h)) = (&mut self.writes, state.as_deref().filter(|h| !h.editing)) {
            w.parts
                .extend(h.virtual_parts.iter().map(|(&i, &v)| (i, v)));
        }
        for ((group, value), mapping) in c
            .effects
            .iter()
            .zip(host_effects)
            .zip([ScalarMapping::EyeBlink, ScalarMapping::LipSync])
        {
            if let Some(effect) = value {
                for &i in group {
                    let v = mapping.sample(|port| {
                        if port == "base" {
                            self.parameters[i]
                        } else {
                            effect
                        }
                    });
                    self.parameters[i] = mix(
                        &c.input.parameters[i],
                        self.parameters[i],
                        v,
                        1.,
                        true,
                        MixMode::Override,
                    );
                }
            }
        }
        if layers.is_empty() && host_effects[0].is_none() {
            if let Some(blink) = state.as_deref_mut().and_then(|h| h.blink.as_mut()) {
                let value = blink.sample(dt);
                for &i in &c.blink_members {
                    if !blink.overridden(&c.input.parameters[i].id) {
                        self.parameters[i] = value;
                    }
                }
            }
        }
        Ok(())
    }
    fn expressions(
        &mut self,
        c: &ControlPlan,
        inputs: &Inputs,
        layers: &[Layer],
        clock: Option<f64>,
    ) -> Result<(), Status> {
        if !inputs.expressions.is_empty() {
            self.components.clear();
            self.components.resize(self.parameters.len(), None);
            let weight = inputs.expressions.evaluate(
                clock,
                layers.last().map_or(0., |l| l.time),
                |index, sample| {
                    let expression = &c.expressions[sample.slot];
                    let elapsed = sample.elapsed;
                    let w = sample.weight;
                    if let Some((code, script)) = &expression.links {
                        code.execute(
                            script,
                            elapsed,
                            1.,
                            &c.input.parameters,
                            &mut self.parameters,
                            None,
                            &mut self.ports,
                            &mut self.port_selection,
                            &mut self.motion,
                            &mut self.meshes,
                            &mut self.model,
                            None,
                        )?;
                    }
                    for &(i, _, _) in &expression.entries {
                        self.components[i]
                            .get_or_insert_with(|| Components::new(self.parameters[i]));
                    }
                    for (i, slot) in self.components.iter_mut().enumerate() {
                        let Some(slot) = slot else { continue };
                        let entry =
                            expression
                                .entries
                                .iter()
                                .find(|row| row.0 == i)
                                .and_then(|row| {
                                    let value = match &row.2 {
                                        Contribution::Fixed(v) => *v,
                                        Contribution::Curve(curve, restricted) => {
                                            crate::motion::sample_motion_curve(
                                                curve,
                                                elapsed,
                                                *restricted,
                                            )
                                        }
                                        Contribution::Port(n) => self.ports[*n]?,
                                    };
                                    Some((row.1, value))
                                });
                        let base = self.parameters[i];
                        let blend = entry.map(|row| row.0);
                        let value = entry.map_or(0., |row| row.1);
                        if let Some(share) = sample.share {
                            slot.interpolate(Components::target(base, blend, value), share);
                        } else {
                            slot.merge(index, base, blend, value, w);
                        }
                    }
                    Ok::<_, Status>(())
                },
            )?;
            for (i, slot) in self.components.iter().enumerate() {
                if let Some(slot) = slot {
                    self.parameters[i] =
                        slot.apply(&c.input.parameters[i], self.parameters[i], weight);
                }
            }
        }
        Ok(())
    }
    fn character(&mut self, c: &ControlPlan, clock: f64) -> Result<(), Status> {
        for (param, x) in c.input.parameters.iter().zip(&mut self.parameters) {
            if !x.is_finite() {
                return Err(invalid(&param.id));
            }
            *x = normalize(&param.into(), *x).0;
        }
        if let Some(code) = c.calls.get("character") {
            if let Some(w) = &mut self.writes {
                w.before_character.clone_from(&self.parameters);
            }
            code.execute(
                &c.input.functions["character"],
                clock as f32,
                1.,
                &c.input.parameters,
                &mut self.parameters,
                None,
                &mut self.ports,
                &mut self.port_selection,
                &mut self.character,
                &mut self.meshes,
                &mut self.model,
                None,
            )?;
        }
        Ok(())
    }
    fn physics(
        &mut self,
        c: &ControlPlan,
        state: Option<&mut History>,
        clock: f64,
        display: bool,
        dt: f32,
    ) -> Result<(), Status> {
        if let Some(h) = state {
            h.time = clock;
            if let Some(asset) = c.input.physics.as_ref().filter(|_| !h.editing) {
                let solver = h.solver.get_or_insert_with(|| {
                    crate::particles::System::new(
                        Some(asset),
                        c.input.parameters.iter().map(|p| p.default_value).collect(),
                    )
                });
                if display || dt == 0. && solver.solved {
                    solver.reapply(c, asset, &mut self.parameters, &mut ());
                } else if !solver.evaluate(c, asset, &mut self.parameters, dt, &mut ()) {
                    return Err(invalid("Physics substep limit"));
                }
                for (param, x) in c.input.parameters.iter().zip(&self.parameters) {
                    if !x.is_finite() {
                        return Err(invalid(&param.id));
                    }
                }
            }
        }
        Ok(())
    }
    fn pose(
        &mut self,
        c: &ControlPlan,
        state: Option<&mut History>,
        dt: f32,
    ) -> Result<(), Status> {
        if let Some(h) = state {
            if !c.input.pose.is_empty() {
                if h.opacities.is_empty() {
                    for &(i, value) in &c.pose_defaults {
                        h.opacities.insert(c.input.parts[i].id.clone(), value);
                    }
                }
                crate::parameters::pose(
                    &c.input.pose,
                    &mut h.opacities,
                    c.input.pose_fade,
                    if h.editing { f32::MAX } else { dt },
                    |id| {
                        let i = c.parts[id];
                        c.part_controls[i].map_or(self.parts[i], |j| self.parameters[j])
                    },
                    |_, _, _, _, _, _| {},
                );
            }
        }
        Ok(())
    }
}

impl CompiledModel {
    pub(super) fn part_index(&self, part: Binding, value: Option<f32>) -> Result<usize, Status> {
        if value.is_some_and(|v| !(0. ..=1.).contains(&v)) {
            return Err(invalid("Invalid part opacity"));
        }
        self.binding_index(part, ObjectKind::Part)
    }
}
impl Inputs {
    pub(super) fn part(&mut self, i: usize, value: Option<f32>) {
        if let Some(v) = value {
            self.parts.insert(i, v);
        } else {
            self.parts.remove(&i);
        }
    }
}
