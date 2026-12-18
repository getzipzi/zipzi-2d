//! Enumerate the scalar properties once, then apply the chosen host's rules.
use super::DocumentState;
use crate::document::MeshAppearanceChannel;
use crate::function::{constraint_input_unit, Contribution, PropertyKey, Unit, CHARACTER_INSTANCE};
use crate::skeleton::{BoneChannel, SlotColorChannel};
use crate::Status;
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize)]
pub struct PropertyDescriptor {
    pub key: PropertyKey,
    pub unit: Unit,
    pub contribution: Contribution,
    pub neutral: f32,
    pub applications: Vec<String>,
    pub unavailable: Option<&'static str>,
    pub requires_confirmation: bool,
}

#[derive(Clone, Copy)]
pub enum PropertyHost<'a> {
    Parameter(&'a str),
    Motion(&'a str),
}

impl DocumentState {
    pub fn scalar_properties(
        &self,
        host: PropertyHost<'_>,
    ) -> Result<Vec<PropertyDescriptor>, Status> {
        use Contribution::*;
        use PropertyKey as K;
        let (owner, axis) = match host {
            PropertyHost::Parameter(id) => {
                self.parameter(id)
                    .ok_or_else(|| Status::error("MISSING_PARAMETER", id))?;
                (CHARACTER_INSTANCE, Some(id))
            }
            PropertyHost::Motion(id) => {
                self.motion(id)
                    .ok_or_else(|| Status::error("MISSING_MOTION", id))?;
                (id, None)
            }
        };
        let mut writers = HashMap::<_, Vec<_>>::new();
        let mut record = |app: &crate::function::Application| {
            if let Some(key) = app.target.property_key() {
                writers.entry(key).or_default().push(app.id.clone());
            }
        };
        self.function_applications(owner).for_each(&mut record);
        if let Some(m) = self.motion_source(owner).filter(|_| axis.is_none()) {
            for track in m.curves.iter() {
                record(&track.application);
            }
            for track in m.skeletal.iter().flat_map(|s| s.timelines.iter()) {
                record(&track.application);
            }
        }
        let model = self.content.model();
        let mut properties = Vec::new();
        let mut push = |key: PropertyKey, unit, contribution, neutral| {
            let applications = writers.remove(&key).unwrap_or_default();
            let rotation = axis.is_some()
                && matches!(
                    key,
                    K::Bone {
                        channel: BoneChannel::Rotation,
                        ..
                    }
                );
            let unavailable = if key
                .object()
                .is_some_and(|id| model.authoring_unlocked(id).is_err())
                || (axis.is_none() && self.editor_state().get(owner).locked)
            {
                Some("OBJECT_LOCKED")
            } else if matches!(&key, K::Parameter {parameter} if Some(parameter.as_str()) == axis) {
                Some("FUNCTION_CYCLE")
            } else if !applications.is_empty()
                && !rotation
                && !(axis.is_some() && matches!(key, K::Parameter { .. }))
            {
                Some("BINDING_CONFLICT")
            } else {
                None
            };
            properties.push(PropertyDescriptor {
                key,
                unit,
                contribution,
                neutral,
                requires_confirmation: rotation && !applications.is_empty(),
                applications,
                unavailable,
            });
        };
        for parameter in self.ordered_parameter_ids() {
            let default = self.parameter(&parameter).unwrap().default_value;
            let (mode, neutral) = if axis.is_some() {
                (Offset, 0.)
            } else {
                (Absolute, default)
            };
            push(K::Parameter { parameter }, Unit::Control, mode, neutral);
        }
        for mesh in self.mesh_order() {
            for channel in MeshAppearanceChannel::ALL {
                push(
                    K::MeshAppearance {
                        mesh: mesh.clone(),
                        channel,
                    },
                    Unit::Ratio,
                    Offset,
                    0.,
                );
            }
        }
        for bone in self.bone_order() {
            for channel in BoneChannel::ALL {
                let mode = match channel {
                    BoneChannel::ScaleX | BoneChannel::ScaleY => Factor,
                    _ => Offset,
                };
                push(
                    K::Bone {
                        bone: bone.clone(),
                        channel,
                    },
                    channel.unit(),
                    mode,
                    channel.neutral(),
                );
            }
        }
        for slot in self.slot_order() {
            let s = self.slot(slot).unwrap();
            for channel in SlotColorChannel::ALL {
                if channel.available(s) {
                    push(
                        K::SlotColor {
                            slot: slot.clone(),
                            channel,
                        },
                        Unit::Weight,
                        Absolute,
                        channel.setup_value(s),
                    );
                }
            }
        }
        for constraint in self.skeletal_constraint_order() {
            let c = self.skeletal_constraint(constraint).unwrap();
            for (channel, value) in c.setup_channels() {
                if let Some(unit) = constraint_input_unit(c, channel) {
                    push(
                        K::Constraint {
                            constraint: constraint.clone(),
                            channel,
                        },
                        unit,
                        Absolute,
                        value,
                    );
                }
            }
        }
        Ok(properties)
    }
}
