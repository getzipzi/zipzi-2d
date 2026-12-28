//! Parameter physics. Callers own the projection, clock and observation sinks.
use crate::parameters::set_value;
use std::collections::BTreeMap;
use zipzi_contract::{
    animation::PhysicsOutputSnapshot,
    model::Parameter,
    physics::{PhysicsAxis, PhysicsInput, PhysicsOutput, PhysicsRange, PhysicsSetting},
};
pub trait Source {
    fn parameter(&self, id: &str) -> Option<&Parameter>;
}
/// Address a particle channel by (setting, channel). Authoring can resolve
/// document IDs live, while compiled actors bind the same slots once.
pub trait Bindings {
    type Values: Clone;
    fn input(
        &self,
        asset: &ExecutablePhysics,
        slot: (usize, usize),
        values: &Self::Values,
    ) -> (Option<&Parameter>, Option<f32>);
    fn output<'a>(
        &self,
        asset: &ExecutablePhysics,
        slot: (usize, usize),
        values: &'a mut Self::Values,
    ) -> Option<(&Parameter, &'a mut f32)>;
    fn interpolate(
        values: &Self::Values,
        previous: &mut Self::Values,
        current: &mut Self::Values,
        weight: f32,
    );
}

impl<T: Source> Bindings for T {
    type Values = BTreeMap<String, f32>;
    fn input(
        &self,
        asset: &ExecutablePhysics,
        (group, index): (usize, usize),
        values: &Self::Values,
    ) -> (Option<&Parameter>, Option<f32>) {
        let input = &asset.data.settings[group].inputs[index];
        let id = asset.parameter_bindings.get(&input.source.id);
        (
            id.and_then(|id| self.parameter(id)),
            id.and_then(|id| values.get(id)).copied(),
        )
    }
    fn output<'a>(
        &self,
        asset: &ExecutablePhysics,
        (group, index): (usize, usize),
        values: &'a mut Self::Values,
    ) -> Option<(&Parameter, &'a mut f32)> {
        let output = &asset.data.settings[group].outputs[index];
        let id = asset.parameter_bindings.get(&output.destination.id)?;
        let parameter = self.parameter(id)?;
        if !values.contains_key(id) {
            values.insert(id.clone(), parameter.default_value);
        }
        Some((parameter, values.get_mut(id)?))
    }
    fn interpolate(
        values: &Self::Values,
        previous: &mut Self::Values,
        current: &mut Self::Values,
        weight: f32,
    ) {
        for (id, value) in values {
            let old = previous.get(id).copied().unwrap_or(*value);
            let blended = old * (1.0 - weight) + *value * weight;
            set_value(current, id, blended);
            set_value(previous, id, blended);
        }
    }
}

pub trait Observer {
    fn input(&mut self, _group: usize, _index: usize, _substep: u32, _value: f32, _weight: f32) {}
    fn output(
        &mut self,
        _group: usize,
        _index: usize,
        _substep: Option<u32>,
        _weight: f32,
        _result: &PhysicsOutputSnapshot,
    ) {
    }
}
impl Observer for () {}
#[derive(Debug, Clone)]
pub struct ExecutablePhysics {
    pub data: zipzi_contract::physics::PhysicsDefinition,
    pub parameter_bindings: BTreeMap<String, String>,
}
#[derive(Clone, Copy, Default)]
pub struct Vector {
    pub x: f32,
    pub y: f32,
}
impl Vector {
    fn add(self, rhs: Self) -> Self {
        Self {
            x: self.x + rhs.x,
            y: self.y + rhs.y,
        }
    }
    fn sub(self, rhs: Self) -> Self {
        Self {
            x: self.x - rhs.x,
            y: self.y - rhs.y,
        }
    }
    fn mul(self, scalar: f32) -> Self {
        Self {
            x: self.x * scalar,
            y: self.y * scalar,
        }
    }
    fn normalized(self) -> Self {
        let length = (self.x * self.x + self.y * self.y).sqrt();
        if length == 0.0 {
            Self::default()
        } else {
            self.mul(1.0 / length)
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Particle {
    pub position: Vector,
    pub last_position: Vector,
    pub velocity: Vector,
    pub last_gravity: Vector,
}

#[derive(Default)]
pub struct RigState {
    pub integrations: u64,
    pub stabilizations: u64,
    pub last_substeps: u32,
    pub particles: Vec<Particle>,
    pub input_angle: f32,
    pub current: Vec<f32>,
    pub previous: Vec<f32>,
    pub inputs: Vec<f32>,
    pub outputs: Vec<Option<PhysicsOutputSnapshot>>,
}

impl Clone for RigState {
    fn clone(&self) -> Self {
        let mut copy = Self::default();
        copy.clone_from(self);
        copy
    }

    fn clone_from(&mut self, source: &Self) {
        self.integrations = source.integrations;
        self.stabilizations = source.stabilizations;
        self.last_substeps = source.last_substeps;
        self.particles.clone_from(&source.particles);
        self.input_angle = source.input_angle;
        self.current.clone_from(&source.current);
        self.previous.clone_from(&source.previous);
        // The solver reserves these slots before the first integration.
        // A checkpoint taken before that tick must retain the reservation.
        self.inputs.clear();
        self.inputs.reserve_exact(source.inputs.capacity());
        self.inputs.extend_from_slice(&source.inputs);
        self.outputs.clone_from(&source.outputs);
    }
}

#[derive(Clone)]
pub struct System<V = BTreeMap<String, f32>> {
    pub solved: bool,
    pub remaining: f32,
    pub initialized_inputs: bool,
    pub parameter_cache: V,
    pub input_cache: V,
    pub rigs: Vec<RigState>,
}
impl<V: Clone> System<V> {
    pub fn new(asset: Option<&ExecutablePhysics>, parameter_cache: V) -> Self {
        let rigs = asset
            .map(|asset| {
                asset
                    .data
                    .settings
                    .iter()
                    .map(|setting| {
                        let mut position = Vector::default();
                        let particles = setting
                            .vertices
                            .iter()
                            .enumerate()
                            .map(|(index, vertex)| {
                                if index > 0 {
                                    position.y += vertex.radius;
                                }
                                Particle {
                                    position,
                                    last_position: position,
                                    velocity: Vector::default(),
                                    last_gravity: Vector { x: 0.0, y: 1.0 },
                                }
                            })
                            .collect();
                        RigState {
                            integrations: 0,
                            stabilizations: 0,
                            last_substeps: 0,
                            particles,
                            input_angle: 0.,
                            current: vec![0.0; setting.outputs.len()],
                            previous: vec![0.0; setting.outputs.len()],
                            inputs: Vec::with_capacity(setting.inputs.len()),
                            outputs: vec![None; setting.outputs.len()],
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            solved: false,
            remaining: 0.0,
            initialized_inputs: false,
            input_cache: parameter_cache.clone(),
            parameter_cache,
            rigs,
        }
    }

    /// Read the last solved particle state for a display or stabilized boundary.
    /// The read never advances the integrator or consumes its remainder.
    pub fn reapply(
        &mut self,
        document: &impl Bindings<Values = V>,
        asset: &ExecutablePhysics,
        parameters: &mut V,
        trace: &mut impl Observer,
    ) {
        let alpha = asset
            .data
            .meta
            .fps
            .filter(|v| *v > 0.)
            .map_or(0., |fps| self.remaining / (1. / fps));
        self.apply_outputs(document, asset, parameters, alpha, true, trace);
    }

    pub fn evaluate<B: Bindings<Values = V>>(
        &mut self,
        document: &B,
        asset: &ExecutablePhysics,
        parameters: &mut V,
        dt: f32,
        trace: &mut impl Observer,
    ) -> bool {
        for rig in &mut self.rigs {
            rig.last_substeps = 0;
        }
        if dt <= 0.0 {
            return true;
        }
        if !self.initialized_inputs {
            self.input_cache = parameters.clone();
            self.initialized_inputs = true;
        }
        self.remaining += dt;
        if self.remaining > 5.0 {
            self.remaining = 0.0;
        }
        let step = asset
            .data
            .meta
            .fps
            .filter(|fps| *fps > 0.0)
            .map_or(dt, |fps| 1.0 / fps);
        // The official routine performs one or more fixed steps followed by
        // an interpolation of previous/current rig outputs.
        let mut count = 0;
        while self.remaining >= step && count < 100_000 {
            self.solved = true;
            count += 1;
            let weight = step / self.remaining;
            B::interpolate(
                parameters,
                &mut self.input_cache,
                &mut self.parameter_cache,
                weight,
            );
            for (i, (setting, rig)) in asset.data.settings.iter().zip(&mut self.rigs).enumerate() {
                rig.last_substeps = count;
                rig.integrations += 1;
                rig.step(
                    document,
                    asset,
                    setting,
                    &mut self.parameter_cache,
                    step,
                    trace,
                    i,
                    count,
                );
            }
            self.remaining -= step;
        }
        self.apply_outputs(
            document,
            asset,
            parameters,
            self.remaining / step,
            false,
            trace,
        );
        count < 100_000
    }

    pub fn apply_outputs(
        &mut self,
        document: &impl Bindings<Values = V>,
        asset: &ExecutablePhysics,
        parameters: &mut V,
        alpha: f32,
        reuse_only: bool,
        trace: &mut impl Observer,
    ) {
        for (i, (setting, rig)) in asset.data.settings.iter().zip(&mut self.rigs).enumerate() {
            for (index, output) in setting.outputs.iter().enumerate() {
                if output.vertex_index == 0 || (reuse_only && rig.outputs[index].is_none()) {
                    continue;
                }
                let value = rig.previous[index] * (1.0 - alpha) + rig.current[index] * alpha;
                rig.outputs[index] = write_output(
                    document.output(asset, (i, index), parameters),
                    output,
                    value,
                );
                if let Some(result) = &rig.outputs[index] {
                    trace.output(i, index, None, output.weight, result);
                }
            }
        }
    }

    pub fn stabilize(
        &mut self,
        document: &impl Bindings<Values = V>,
        asset: &ExecutablePhysics,
        parameters: &mut V,
    ) {
        self.parameter_cache = parameters.clone();
        self.solved = true;
        self.input_cache = parameters.clone();
        self.initialized_inputs = true;
        for (group, (setting, rig)) in asset.data.settings.iter().zip(&mut self.rigs).enumerate() {
            rig.last_substeps = 0;
            rig.stabilizations += 1;
            rig.stabilize(document, asset, setting, parameters, group);
        }
    }
}

impl RigState {
    fn step<V>(
        &mut self,
        document: &impl Bindings<Values = V>,
        asset: &ExecutablePhysics,
        setting: &PhysicsSetting,
        parameters: &mut V,
        step: f32,
        trace: &mut impl Observer,
        group: usize,
        substep: u32,
    ) {
        self.previous.clone_from(&self.current);
        let gravity = prepare_particles(self, document, asset, setting, parameters, group);
        for (i, &value) in self.inputs.iter().enumerate() {
            trace.input(group, i, substep, value, setting.inputs[i].weight / 100.);
        }
        update_particles(setting, self, gravity, step);
        for (index, output) in setting.outputs.iter().enumerate() {
            if output.vertex_index == 0 {
                continue;
            }
            let value = output_value(output, &self.particles);
            self.current[index] = value;
            let result = write_output(
                document.output(asset, (group, index), parameters),
                output,
                value,
            );
            if let Some(result) = result {
                trace.output(group, index, Some(substep), output.weight, &result);
            }
        }
    }

    fn stabilize<V>(
        &mut self,
        document: &impl Bindings<Values = V>,
        asset: &ExecutablePhysics,
        setting: &PhysicsSetting,
        parameters: &mut V,
        group: usize,
    ) {
        let gravity = prepare_particles(self, document, asset, setting, parameters, group);
        for index in 1..self.particles.len() {
            let vertex = &setting.vertices[index];
            let force = gravity
                .mul(vertex.acceleration)
                .normalized()
                .mul(vertex.radius);
            let mut position = self.particles[index - 1].position.add(force);
            if position.x.abs() < 0.001 * setting.normalization.position.maximum {
                position.x = 0.0;
            }
            self.particles[index].last_position = self.particles[index].position;
            self.particles[index].position = position;
            self.particles[index].velocity = Vector::default();
            self.particles[index].last_gravity = gravity;
        }
        for (index, output) in setting.outputs.iter().enumerate() {
            if output.vertex_index == 0 {
                continue;
            }
            let value = output_value(output, &self.particles);
            self.current[index] = value;
            self.previous[index] = value;
            self.outputs[index] = write_output(
                document.output(asset, (group, index), parameters),
                output,
                value,
            );
        }
    }
}

fn prepare_particles<V>(
    rig: &mut RigState,
    document: &impl Bindings<Values = V>,
    asset: &ExecutablePhysics,
    setting: &PhysicsSetting,
    values: &V,
    group: usize,
) -> Vector {
    rig.inputs.clear();
    let mut translation = Vector::default();
    let mut angle = 0.0;
    for (index, input) in setting.inputs.iter().enumerate() {
        let (parameter, value) = document.input(asset, (group, index), values);
        rig.inputs.push(value.unwrap_or(0.));
        let Some(parameter) = parameter else {
            continue;
        };
        let value = value.unwrap_or(parameter.default_value);
        let range = if input.kind == PhysicsAxis::Angle {
            setting.normalization.angle
        } else {
            setting.normalization.position
        };
        let normalized = normalize(value, parameter.minimum, parameter.maximum, range, input);
        match input.kind {
            PhysicsAxis::X => translation.x += normalized,
            PhysicsAxis::Y => translation.y += normalized,
            PhysicsAxis::Angle => angle += normalized,
        }
    }
    rig.input_angle = angle;
    let radian = (-angle).to_radians();
    // Framework updates X in place before rotating Y.
    let x = translation.x * radian.cos() - translation.y * radian.sin();
    let y = x * radian.sin() + translation.y * radian.cos();
    rig.particles[0].position = Vector { x, y };
    Vector {
        x: angle.to_radians().sin(),
        y: angle.to_radians().cos(),
    }
    .normalized()
}

fn normalize(
    value: f32,
    minimum: f32,
    maximum: f32,
    range: PhysicsRange,
    input: &PhysicsInput,
) -> f32 {
    let value = value.clamp(minimum, maximum);
    let middle = minimum + (maximum - minimum) / 2.0;
    let deviation = value - middle;
    let result = if deviation > 0.0 && maximum != middle {
        deviation * ((range.maximum - range.default) / (maximum - middle)) + range.default
    } else if deviation < 0.0 && minimum != middle {
        deviation * ((range.minimum - range.default) / (minimum - middle)) + range.default
    } else {
        range.default
    };
    result * (if input.reflect { 1.0 } else { -1.0 }) * (input.weight / 100.0)
}

fn update_particles(setting: &PhysicsSetting, rig: &mut RigState, gravity: Vector, step: f32) {
    for index in 1..rig.particles.len() {
        let vertex = &setting.vertices[index];
        let previous = rig.particles[index - 1].position;
        let particle = &mut rig.particles[index];
        particle.last_position = particle.position;
        let delay = vertex.delay * step * 30.0;
        let mut direction = particle.position.sub(previous);
        let radian = direction_radian(particle.last_gravity, gravity) / 5.0;
        direction.x = radian.cos() * direction.x - direction.y * radian.sin();
        direction.y = radian.sin() * direction.x + direction.y * radian.cos();
        let force = gravity.mul(vertex.acceleration);
        particle.position = previous
            .add(direction)
            .add(particle.velocity.mul(delay))
            .add(force.mul(delay * delay));
        particle.position = previous.add(
            particle
                .position
                .sub(previous)
                .normalized()
                .mul(vertex.radius),
        );
        if particle.position.x.abs() < 0.001 * setting.normalization.position.maximum {
            particle.position.x = 0.0;
        }
        if delay != 0.0 {
            particle.velocity = particle
                .position
                .sub(particle.last_position)
                .mul(vertex.mobility / delay);
        }
        particle.last_gravity = gravity;
    }
}

fn direction_radian(from: Vector, to: Vector) -> f32 {
    let mut result = to.y.atan2(to.x) - from.y.atan2(from.x);
    while result < -std::f32::consts::PI {
        result += std::f32::consts::TAU;
    }
    while result > std::f32::consts::PI {
        result -= std::f32::consts::TAU;
    }
    result
}

fn output_value(output: &PhysicsOutput, particles: &[Particle]) -> f32 {
    let index = output.vertex_index;
    let translation = particles[index].position.sub(particles[index - 1].position);
    let value = match output.kind {
        PhysicsAxis::X | PhysicsAxis::Y => 0.0, // Framework TranslationScale is zero-initialized.
        PhysicsAxis::Angle => {
            let parent = if index >= 2 {
                particles[index - 1]
                    .position
                    .sub(particles[index - 2].position)
            } else {
                Vector { x: 0.0, y: 1.0 }
            };
            direction_radian(parent, translation)
        }
    };
    if output.reflect {
        -value
    } else {
        value
    }
}

fn write_output(
    binding: Option<(&Parameter, &mut f32)>,
    output: &PhysicsOutput,
    raw: f32,
) -> Option<PhysicsOutputSnapshot> {
    let (parameter, slot) = binding?;
    let value = (raw * output.scale).clamp(parameter.minimum, parameter.maximum);
    let current = *slot;
    let weight = output.weight / 100.0;
    *slot = if weight >= 1.0 {
        value
    } else {
        current * (1.0 - weight) + value * weight
    };
    Some(PhysicsOutputSnapshot {
        raw,
        before: current,
        after: *slot,
        clamped: value != raw * output.scale,
    })
}
