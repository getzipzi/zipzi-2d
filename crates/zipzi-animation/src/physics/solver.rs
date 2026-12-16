use super::{Particle, PhysicsOutputSnapshot, RigState, Vector};
use crate::parameter_values::set_value;
use std::collections::BTreeMap;
use zipzi_core::{
    physics::{PhysicsAxis, PhysicsInput, PhysicsOutput, PhysicsRange, PhysicsSetting},
    state::{DocumentState, ExecutablePhysics},
};

impl RigState {
    pub(super) fn step(
        &mut self,
        document: &DocumentState,
        asset: &ExecutablePhysics,
        setting: &PhysicsSetting,
        parameters: &mut BTreeMap<String, f32>,
        step: f32,
        mut trace: Option<(
            &mut crate::FunctionTrace,
            &zipzi_core::state::PhysicsGroupSlots,
            u32,
        )>,
    ) {
        self.previous.clone_from(&self.current);
        let gravity = prepare_particles(self, document, asset, setting, parameters);
        if let Some((t, slots, substep)) = &mut trace {
            for (i, value) in self.inputs.iter().enumerate() {
                t.write(
                    zipzi_core::function::SourceKind::PhysicsInput,
                    &slots.group_id,
                    &slots.inputs.runtime_to_native[i],
                    crate::Contribution {
                        substep: Some(*substep),
                        value: Some(*value),
                        weight: Some(setting.inputs[i].weight / 100.),
                        ..Default::default()
                    },
                );
            }
        }
        update_particles(setting, self, gravity, step);
        for (index, output) in setting.outputs.iter().enumerate() {
            if output.vertex_index == 0 {
                continue;
            }
            let value = output_value(output, &self.particles);
            self.current[index] = value;
            let result = write_output(document, asset, output, value, parameters);
            if let (Some((t, slots, substep)), Some(result)) = (&mut trace, result) {
                t.physics_output(slots, index, Some(*substep), output.weight, &result);
            }
        }
    }

    pub(super) fn stabilize(
        &mut self,
        document: &DocumentState,
        asset: &ExecutablePhysics,
        setting: &PhysicsSetting,
        parameters: &mut BTreeMap<String, f32>,
    ) {
        let gravity = prepare_particles(self, document, asset, setting, parameters);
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
            self.outputs[index] = write_output(document, asset, output, value, parameters);
        }
    }
}

fn prepare_particles(
    rig: &mut RigState,
    document: &DocumentState,
    asset: &ExecutablePhysics,
    setting: &PhysicsSetting,
    values: &BTreeMap<String, f32>,
) -> Vector {
    rig.inputs.clear();
    let mut translation = Vector::default();
    let mut angle = 0.0;
    for input in &setting.inputs {
        let id = asset.parameter_bindings.get(&input.source.id);
        let value = id.and_then(|id| values.get(id)).copied();
        rig.inputs.push(value.unwrap_or(0.));
        let Some(parameter) = id.and_then(|id| document.parameter(id)) else {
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

pub(super) fn write_output(
    document: &DocumentState,
    asset: &ExecutablePhysics,
    output: &PhysicsOutput,
    raw: f32,
    values: &mut BTreeMap<String, f32>,
) -> Option<PhysicsOutputSnapshot> {
    let id = asset.parameter_bindings.get(&output.destination.id)?;
    let parameter = document.parameter(id)?;
    let value = (raw * output.scale).clamp(parameter.minimum, parameter.maximum);
    let current = values.get(id).copied().unwrap_or(parameter.default_value);
    let weight = output.weight / 100.0;
    set_value(
        values,
        id,
        if weight >= 1.0 {
            value
        } else {
            current * (1.0 - weight) + value * weight
        },
    );
    Some(PhysicsOutputSnapshot {
        raw,
        before: current,
        after: values[id],
        clamped: value != raw * output.scale,
    })
}
