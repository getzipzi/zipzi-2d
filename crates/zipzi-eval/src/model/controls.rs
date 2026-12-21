//! Dense bindings for scalar motion and host input, absent on plain skeletons.
use super::*;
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
        MotionTrack,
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
    target: Target,
}
enum Target {
    Parameter(usize),
    Part(usize),
    Mesh(usize, MeshAppearanceChannel),
    Opacity,
    Effect(usize),
    Scene,
    Virtual,
}
#[derive(Default, Clone)]
pub(super) struct Inputs {
    pub interactive: Option<u32>,
    pub fades: Vec<crate::mixing::Envelope>,
    pub overrides: Vec<(usize, f32)>,
    pub expressions: Vec<(usize, f32)>,
    pub starts: HashMap<usize, f64>,
    pub effects: [Option<f32>; 2],
}
#[derive(Clone, Default)]
pub(super) struct Values {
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
    parts: Vec<f32>,
    keyed: Vec<bool>,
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
                                initial,
                                segments,
                                fps,
                                restricted,
                            }),
                        ) if *fps > 0.
                            && fps.is_finite()
                            && initial.value.is_finite()
                            && segments.iter().all(|s| s.frame_step.normalized().is_some()) =>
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
        if input.transforms.is_empty()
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
            bones,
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
            for s in &asset.data.settings {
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
                    Some(PropertyKey::Parameter { parameter }) => {
                        Target::Parameter(find(&self.parameters, parameter)?)
                    }
                    Some(PropertyKey::PartOpacity { part }) => {
                        Target::Part(find(&self.parts, part)?)
                    }
                    Some(PropertyKey::MeshAppearance { mesh, channel }) => {
                        Target::Mesh(find(&self.meshes, mesh)?, *channel)
                    }
                    Some(PropertyKey::ModelOpacity) => Target::Opacity,
                    Some(key) if key.scene_scalar().is_some() => Target::Scene,
                    None => match t.target.model_channel() {
                        Some("EyeBlink") => Target::Effect(0),
                        Some("LipSync") => Target::Effect(1),
                        Some("Opacity") => Target::Opacity,
                        _ => Target::Virtual,
                    },
                    _ => {
                        return Err(unsupported(format!(
                            "motion {} track {} {:?}",
                            m.id, t.id, t.target
                        )))
                    }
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
    time: f64,
    blink: Option<crate::parameters::AutoEyeBlink>,
    solver: Option<crate::particles::System>,
    parameters: BTreeMap<String, f32>,
    opacities: BTreeMap<String, f32>,
}
impl crate::particles::Source for ControlPlan {
    fn parameter(&self, id: &str) -> Option<&Parameter> {
        self.parameters.get(id).map(|i| &self.input.parameters[*i])
    }
}
impl Values {
    fn write_part(
        parameters: &mut [f32],
        parts: &mut [f32],
        c: &ControlPlan,
        i: usize,
        value: f32,
        baseline: Option<&mut [f32]>,
    ) {
        if let Some(j) = c.part_controls[i] {
            let p = &c.input.parameters[j];
            parameters[j] = value.clamp(p.minimum, p.maximum);
            if let Some(base) = baseline {
                base[j] = parameters[j];
            }
        } else {
            parts[i] = value;
        }
    }

    pub fn evaluate(
        &mut self,
        p: &Program,
        c: &ControlPlan,
        inputs: &Inputs,
        layers: &[Layer],
        history: Option<(f64, bool, &mut History)>,
    ) -> Result<(), Status> {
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
        if let Some(h) = state.as_deref_mut().filter(|h| !h.editing) {
            if h.baseline.is_empty() {
                h.baseline.clone_from(&self.parameters);
            } else {
                self.parameters.copy_from_slice(&h.baseline);
            }
        }
        let dt = state
            .as_ref()
            .map_or(0., |s| (clock as f32 - s.time as f32).max(0.));
        self.meshes.clear();
        self.meshes.extend(p.meshes.iter().map(|v| v.appearance));
        self.model = 1.;
        let mut host_effects = inputs.effects;
        for (layer, l) in layers.iter().enumerate() {
            let plan = &p.motions[l.motion.index];
            let m = &plan.input;
            let mut effects = [None; 2];
            let sample = |t: &MotionTrack, b: &Curve| {
                sample_track(
                    t,
                    &b.curve,
                    l.time,
                    m.looping,
                    m.duration,
                    m.fps,
                    m.restricted,
                )
            };
            for (t, b) in m.scalar_tracks.iter().zip(&plan.curves) {
                match b.target {
                    Target::Opacity => self.model = sample(t, b),
                    Target::Effect(i) if !c.effects[i].is_empty() => {
                        effects[i] = Some(sample(t, b));
                        host_effects[i] = None;
                    }
                    _ => {}
                }
            }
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
            use calls::Control;
            let calls = self.layer_calls.get(layer);
            if let Some(writes) = calls {
                for (i, value) in writes.effects.iter().enumerate() {
                    if !c.effects[i].is_empty() && value.is_some() {
                        effects[i] = *value;
                        host_effects[i] = None;
                    }
                }
            }
            let has_effects = effects.iter().any(Option::is_some);
            self.keyed.clear();
            if has_effects {
                self.keyed.resize(self.parameters.len(), false);
            }
            let mut motion = crate::parameters::MotionMix {
                mode: l.mode,
                baseline: state
                    .as_deref_mut()
                    .filter(|h| !h.editing)
                    .map(|h| h.baseline.as_mut_slice()),
                groups: &c.effects,
                effects,
                keyed: &mut self.keyed,
            };
            let offset = l
                .mode
                .for_delta(zipzi_contract::function::Contribution::Offset);
            let mut mesh_offset = |i: usize, ch: MeshAppearanceChannel, v: f32, w: f32| {
                let setup = ch.get(p.meshes[i].appearance);
                let before = ch.get(self.meshes[i]) - setup;
                ch.set(&mut self.meshes[i], setup + offset.apply(before, v, w));
            };
            for (t, b) in m.scalar_tracks.iter().zip(&plan.curves) {
                let weight = inputs
                    .fades
                    .get(layer)
                    .map_or(l.weight, |fade| fade.track(t, l.weight));
                let v = sample(t, b);
                if !v.is_finite() {
                    return Err(invalid(&t.id));
                }
                match b.target {
                    Target::Scene => {
                        let key = t.target.property().unwrap();
                        if key.is_reflection() && l.time < t.initial.time {
                            continue;
                        }
                        let id = key.object().ok_or_else(|| invalid(&t.id))?;
                        self.scene
                            .changes
                            .entry(id.into())
                            .or_default()
                            .mix(key, v, weight, l.mode);
                    }
                    Target::Parameter(i) => {
                        self.parameters[i] =
                            motion.write(&c.input.parameters[i], i, self.parameters[i], v, weight);
                    }
                    Target::Part(i) if !has_effects => {
                        Self::write_part(
                            &mut self.parameters,
                            &mut self.parts,
                            c,
                            i,
                            v,
                            motion.baseline.as_deref_mut(),
                        );
                    }
                    Target::Mesh(i, ch) => mesh_offset(i, ch, v, weight),
                    _ => {}
                }
            }
            let mut warp = |id: &str, keys: &[WarpKey], time| {
                if let Some(points) = WarpKey::sample(keys, time) {
                    let changes = &mut self.scene.changes.entry(id.into()).or_default().warp;
                    changes.resize(points.len(), Vec2::default());
                    for (v, d) in changes.iter_mut().zip(points) {
                        v.x = offset.apply(v.x, d.x, l.weight);
                        v.y = offset.apply(v.y, d.y, l.weight);
                    }
                }
            };
            for (id, track) in &m.channels.warps {
                warp(id, &track.keys, l.time);
            }
            let writes = calls.map_or(&[][..], |v| v.controls.as_slice());
            use zipzi_contract::function::playback::{Statement, Track};
            for &(step, target, time, _) in writes {
                if matches!(target, Control::Warp) {
                    let Statement::Sample { track, .. } =
                        &c.input.functions[&m.id].statements[step]
                    else {
                        unreachable!()
                    };
                    let Track::Warp { deformer, keys } = track.as_ref() else {
                        unreachable!()
                    };
                    warp(deformer, keys, time);
                }
            }
            for &(step, target, v, w) in writes {
                match target {
                    Control::Parameter(i) => {
                        self.parameters[i] =
                            motion.write(&c.input.parameters[i], i, self.parameters[i], v, w)
                    }
                    Control::Mesh(i, ch) => mesh_offset(i, ch, v, w),
                    Control::Part(i) if !has_effects => Self::write_part(
                        &mut self.parameters,
                        &mut self.parts,
                        c,
                        i,
                        v,
                        motion.baseline.as_deref_mut(),
                    ),
                    Control::Scene => {
                        let Statement::Write { target: key, .. } =
                            &c.input.functions[&m.id].statements[step]
                        else {
                            unreachable!()
                        };
                        self.scene
                            .changes
                            .entry(key.object().unwrap().into())
                            .or_default()
                            .mix(key, v, w, l.mode);
                    }
                    _ => {}
                }
            }
            if has_effects {
                motion.write_unkeyed(&c.input.parameters, &mut self.parameters, l.weight);
                // A part may share its control with an effect member. In that
                // case the part track is the final write of this motion.
                for (t, b) in m.scalar_tracks.iter().zip(&plan.curves) {
                    if let Target::Part(i) = b.target {
                        Self::write_part(
                            &mut self.parameters,
                            &mut self.parts,
                            c,
                            i,
                            sample(t, b),
                            motion.baseline.as_deref_mut(),
                        );
                    }
                }
                for &(_, target, v, _) in writes {
                    if let Control::Part(i) = target {
                        Self::write_part(
                            &mut self.parameters,
                            &mut self.parts,
                            c,
                            i,
                            v,
                            motion.baseline.as_deref_mut(),
                        );
                    }
                }
            }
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
        if let (Some(seed), Some(h)) = (
            inputs.interactive,
            state
                .as_deref_mut()
                .filter(|_| layers.is_empty() && host_effects[0].is_none()),
        ) {
            let blink = h.blink.get_or_insert_with(|| {
                crate::parameters::AutoEyeBlink::new(
                    seed,
                    c.input
                        .blink_timing
                        .unwrap_or(zipzi_contract::function::AutoEyeBlinkDef::STANDARD),
                )
            });
            let value = blink.sample(dt);
            for &i in &c.blink_members {
                self.parameters[i] = value;
            }
        }
        for &(i, v) in &inputs.overrides {
            self.parameters[i] = v;
        }
        if !inputs.expressions.is_empty() {
            self.components.clear();
            self.components.resize(self.parameters.len(), None);
            let mut weight = 0.;
            for (index, &(e, w)) in inputs.expressions.iter().enumerate() {
                let expression = &c.expressions[e];
                let elapsed = if state.is_some() {
                    (clock - inputs.starts.get(&e).copied().unwrap_or(0.)).max(0.) as f32
                } else {
                    layers.last().map_or(0., |l| l.time)
                };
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
                weight += w;
                for &(i, _, _) in &expression.entries {
                    self.components[i].get_or_insert_with(|| Components::new(self.parameters[i]));
                }
                for (i, slot) in self.components.iter_mut().enumerate() {
                    let Some(slot) = slot else { continue };
                    let entry = expression
                        .entries
                        .iter()
                        .find(|row| row.0 == i)
                        .and_then(|row| {
                            let value = match &row.2 {
                                Contribution::Fixed(v) => *v,
                                Contribution::Curve(curve, restricted) => {
                                    crate::motion::sample_motion_curve(curve, elapsed, *restricted)
                                }
                                Contribution::Port(n) => self.ports[*n]?,
                            };
                            Some((row.1, value))
                        });
                    slot.merge(
                        index,
                        self.parameters[i],
                        entry.map(|row| row.0),
                        entry.map_or(0., |row| row.1),
                        w,
                    );
                }
            }
            for (i, slot) in self.components.iter().enumerate() {
                if let Some(slot) = slot {
                    self.parameters[i] =
                        slot.apply(&c.input.parameters[i], self.parameters[i], weight.min(1.));
                }
            }
        }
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
        for (param, x) in c.input.parameters.iter().zip(&mut self.parameters) {
            if !x.is_finite() {
                return Err(invalid(&param.id));
            }
            *x = normalize(&param.into(), *x).0;
        }
        if let Some(code) = c.calls.get("character") {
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
        if let Some(h) = state.as_deref_mut() {
            h.time = clock;
            if let Some(asset) = c.input.physics.as_ref().filter(|_| !h.editing) {
                let solver = h.solver.get_or_insert_with(|| {
                    crate::particles::System::new(
                        Some(asset),
                        c.input
                            .parameters
                            .iter()
                            .map(|p| (p.id.clone(), p.default_value))
                            .collect(),
                    )
                });
                for (param, &x) in c.input.parameters.iter().zip(&self.parameters) {
                    crate::parameters::set_value(&mut h.parameters, &param.id, x);
                }
                if display || dt == 0. && solver.solved {
                    let alpha = asset
                        .data
                        .meta
                        .fps
                        .filter(|v| *v > 0.)
                        .map_or(0., |v| solver.remaining / (1. / v));
                    solver.apply_outputs(c, asset, &mut h.parameters, alpha, true, &mut ());
                } else if !solver.evaluate(c, asset, &mut h.parameters, dt, &mut ()) {
                    return Err(invalid("Physics substep limit"));
                }
                for (param, x) in c.input.parameters.iter().zip(&mut self.parameters) {
                    *x = h.parameters[&param.id];
                    if !x.is_finite() {
                        return Err(invalid(&param.id));
                    }
                }
            }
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
        for (i, attr) in self.meshes.iter_mut().enumerate() {
            for &part in &c.part_chain[i] {
                attr.opacity *= state
                    .as_ref()
                    .and_then(|h| h.opacities.get(&c.input.parts[part].id))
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
