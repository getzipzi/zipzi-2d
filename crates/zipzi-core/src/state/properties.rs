//! Enumerate the properties once, then apply the chosen host's rules.
use super::{DocumentBuilder, DocumentState, RootDomain};
use crate::document::MeshAppearanceChannel;
use crate::function::MixMode;
use crate::function::{constraint_input_unit, Contribution, PropertyKey, Unit, CHARACTER_INSTANCE};
use crate::skeleton::{BoneChannel, SlotColorChannel};
use crate::Status;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize)]
pub struct PropertyDescriptor {
    pub key: PropertyKey,
    /// Actual write address when Part.Opacity is a real parameter.
    pub resolved: Option<PropertyKey>,
    pub diagnostic: Option<&'static str>,
    pub unit: Option<Unit>,
    pub contribution: Contribution,
    pub neutral: Option<f32>,
    /// The character's absolute table remains visible from a motion track.
    pub absolute_application: Option<String>,
    /// Applications in the selected host and contribution layer.
    pub applications: Vec<String>,
    pub unavailable: Option<&'static str>,
    pub requires_confirmation: bool,
}

#[derive(Clone, Copy)]
pub enum PropertyHost<'a> {
    Parameter(&'a str),
    Motion(&'a str),
}

impl<'a> PropertyHost<'a> {
    fn address(self) -> (&'a str, &'a str) {
        match self {
            Self::Parameter(id) => (CHARACTER_INSTANCE, id),
            Self::Motion(id) => (id, "time"),
        }
    }
}

document_reads! {
    /// Explicit output policy. Older instances keep the contribution
    /// defined by each application until the author selects a mode.
    pub fn function_mix(&self, host: PropertyHost<'_>) -> Option<MixMode> {
        let (owner, axis) = host.address();
        self.content.function_wiring.mix_modes.get(owner)?.get(axis).copied()
    }

    /// Initial policy for new scalar outputs and the Function inspector.
    pub fn function_mix_or_default(&self, host: PropertyHost<'_>) -> MixMode {
        self.function_mix(host).unwrap_or_else(|| match host {
            PropertyHost::Parameter(id)
                if self.parameter(id).is_some_and(|p| p.kind == crate::ParameterKind::BlendShape) =>
            {
                MixMode::Additive
            }
            _ => MixMode::Override,
        })
    }
}

impl DocumentBuilder {
    pub fn set_function_mix(
        &mut self,
        host: PropertyHost<'_>,
        mode: Option<MixMode>,
    ) -> Result<(), Status> {
        self.write(|this| {
            let id = match host {
                PropertyHost::Parameter(id) if this.parameter(id).is_none() => {
                    return Err(Status::error("MISSING_PARAMETER", id))
                }
                PropertyHost::Motion(id) if this.motion(id).is_none() => {
                    return Err(Status::error("MISSING_MOTION", id))
                }
                PropertyHost::Parameter(id) | PropertyHost::Motion(id) => id,
            };
            this.authoring_unlocked(id)?;
            this.write_function_mix(host, mode);
            Ok(())
        })
    }

    pub(super) fn write_function_mix(&mut self, host: PropertyHost<'_>, mode: Option<MixMode>) {
        if self.function_mix(host) == mode {
            return;
        }
        let (owner, axis) = host.address();
        let modes = &mut Arc::make_mut(&mut self.content.function_wiring).mix_modes;
        if let Some(mode) = mode {
            modes
                .entry(owner.to_owned())
                .or_default()
                .insert(axis.to_owned(), mode);
        } else if let Some(axes) = modes.get_mut(owner) {
            axes.remove(axis);
            if axes.is_empty() {
                modes.remove(owner);
            }
        }
        self.roots_touched.insert(RootDomain::Functions);
    }
}

impl DocumentState {
    /// The same fields are projected from ordinary forms and independently
    /// addressable by an axis or a motion.
    pub fn scene_fields(&self, id: &str) -> Vec<PropertyKey> {
        use PropertyKey as K;
        if let Some(t) = self.transform(id) {
            let mut fields = Vec::new();
            if t.warp().is_some() {
                fields.push(K::WarpPoints {
                    deformer: id.into(),
                });
            }
            if t.rotation().is_some() {
                fields.extend(
                    crate::function::RotationChannel::ALL.map(|channel| K::Rotation {
                        deformer: id.into(),
                        channel,
                    }),
                );
            }
            fields.extend(
                MeshAppearanceChannel::ALL.map(|channel| K::DeformerAppearance {
                    deformer: id.into(),
                    channel,
                }),
            );
            fields
        } else if self.part(id).is_some() {
            vec![K::PartOrder { part: id.into() }]
        } else if self.glue(id).is_some() {
            vec![K::GlueIntensity { glue: id.into() }]
        } else {
            vec![]
        }
    }

    pub fn properties(&self, host: PropertyHost<'_>) -> Result<Vec<PropertyDescriptor>, Status> {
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
        let mut absolute = HashMap::new();
        for id in self.binding_order() {
            let Some(group) = self.mesh_shape(id) else {
                continue;
            };
            let crate::function::Target::MeshDomain { mesh_id } = &group.application.target else {
                continue;
            };
            for (_, app) in group.ports.edges(id, mesh_id) {
                if let Some(key) = app.target.property_key() {
                    absolute.insert(key, app.id);
                }
            }
        }
        // Projected calls can have arbitrary export and application IDs.
        for app in self.function_applications(CHARACTER_INSTANCE) {
            if let Some(key) = app.target.mesh_absolute() {
                absolute.insert(key.clone(), app.id.clone());
            }
        }
        for id in self.scene_binding_order() {
            let shape = self.scene_function(id).unwrap();
            let target = shape.layout().target;
            for key in self.scene_fields(target) {
                absolute.insert(key, shape.application().id.clone());
            }
        }
        for id in self.glue_order() {
            if let Some(grid) = self.glue_grid(id) {
                absolute.insert(
                    K::GlueIntensity { glue: id.clone() },
                    grid.application.id.clone(),
                );
            }
        }
        let mut writers = HashMap::<_, Vec<_>>::new();
        let mut record = |app: &crate::function::Application| {
            if app.target.mesh_absolute().is_some() && owner == CHARACTER_INSTANCE {
                return;
            }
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
        let mut aliases = HashMap::new();
        for part in self.part_order() {
            if let Some(parameter) = self.real_parameter_for_part(part) {
                let k = K::PartOpacity { part: part.clone() };
                let p = K::Parameter {
                    parameter: parameter.id.clone(),
                };
                let a = writers.get(&k).cloned().unwrap_or_default();
                let b = writers.get(&p).cloned().unwrap_or_default();
                aliases.insert(k.clone(), p.clone());
                writers.entry(k).or_default().extend(b);
                writers.entry(p).or_default().extend(a);
            }
        }
        let model = self.content.model();
        // All channels on an object share the same inherited authoring lock.
        // Limit memoization to this enumeration of one immutable snapshot.
        let mut locks = HashMap::<String, bool>::new();
        let mut locked = |id: &str| {
            if let Some(value) = locks.get(id) {
                return *value;
            }
            let value = model.authoring_unlocked(id).is_err();
            locks.insert(id.to_owned(), value);
            value
        };
        let mut properties = Vec::new();
        let mut push = |key: PropertyKey,
                        unit: Option<Unit>,
                        contribution,
                        neutral: Option<f32>| {
            let applications = writers.remove(&key).unwrap_or_default();
            let rotation = axis.is_some()
                && matches!(
                    key,
                    K::Bone {
                        channel: BoneChannel::Rotation,
                        ..
                    }
                );
            let resolved = aliases.remove(&key);
            let virtual_part = matches!(key, K::PartOpacity { .. }) && resolved.is_none();
            let diagnostic =
                (virtual_part && self.pose().is_none()).then_some("PART_OPACITY_WITHOUT_POSE");
            let unavailable = if virtual_part && axis.is_some() {
                Some("POSE_PLAYBACK_REQUIRED")
            } else if resolved
                .as_ref()
                .and_then(|k| k.object())
                .is_some_and(|id| Some(id) == axis)
            {
                Some("FUNCTION_CYCLE")
            } else if resolved
                .as_ref()
                .and_then(|k| k.object())
                .is_some_and(&mut locked)
                || key.object().is_some_and(&mut locked)
                || (axis.is_none() && self.editor_state().get(owner).locked)
            {
                Some("OBJECT_LOCKED")
            } else if matches!(&key, K::Parameter {parameter} if Some(parameter.as_str()) == axis) {
                Some("FUNCTION_CYCLE")
            } else if matches!(&key, K::MeshGeometry{mesh} if self.mesh(mesh).is_none_or(|m|m.vertex_ids.is_empty()))
            {
                Some("EMPTY_MESH")
            } else if !applications.is_empty()
                && !rotation
                && !(axis.is_some() && matches!(key, K::Parameter { .. }))
            {
                Some("BINDING_CONFLICT")
            } else {
                None
            };
            properties.push(PropertyDescriptor {
                resolved,
                diagnostic,
                absolute_application: absolute.remove(&key),
                key,
                unit,
                contribution,
                neutral,
                requires_confirmation: rotation && !applications.is_empty(),
                applications,
                unavailable,
            });
        };
        use crate::function::StepTarget as T;
        for slot in self.slot_order() {
            for member in [
                T::Attachment { slot: slot.clone() },
                T::SlotOrder { slot: slot.clone() },
            ] {
                push(K::Selection { member }, None, Selection, None);
            }
        }
        for mesh in self.mesh_order() {
            push(K::MeshGeometry { mesh: mesh.clone() }, None, Offset, None);
            if self.slot_for_mesh(mesh).is_none() {
                push(
                    K::Selection {
                        member: T::MeshOrder { mesh: mesh.clone() },
                    },
                    None,
                    Selection,
                    None,
                );
            }
            if self.sequence_source(mesh).is_ok_and(|(id, _)| id == mesh) {
                push(
                    K::Selection {
                        member: T::Sequence { mesh: mesh.clone() },
                    },
                    None,
                    Selection,
                    None,
                );
            }
        }
        for id in self.transform_order() {
            if self.transform(id).is_some_and(|t| t.warp().is_some()) {
                push(
                    K::WarpPoints {
                        deformer: id.clone(),
                    },
                    None,
                    Offset,
                    None,
                );
            }
        }
        let mut push = |key, unit, mode, neutral| push(key, Some(unit), mode, Some(neutral));
        for id in self
            .transform_order()
            .iter()
            .chain(self.part_order())
            .chain(self.glue_order())
        {
            for key in self.scene_fields(id) {
                if let Some(s) = key.scene_scalar() {
                    push(key, s.unit, s.contribution, s.neutral);
                }
            }
        }
        push(K::ModelOpacity, Unit::Control, Absolute, 1.);
        for part in self.part_order() {
            let v = self
                .real_parameter_for_part(part)
                .map_or(1., |p| p.default_value);
            push(
                K::PartOpacity { part: part.clone() },
                Unit::Control,
                Absolute,
                v,
            );
        }
        let mix = self.function_mix_or_default(host);
        for parameter in self.ordered_parameter_ids() {
            let p = self.parameter(&parameter).unwrap();
            let (_, unit, neutral) = mix.parameter_domain(p.minimum, p.maximum, p.default_value);
            let mode = match mix {
                MixMode::Additive => Offset,
                MixMode::Multiply => Factor,
                MixMode::Override => Absolute,
            };
            push(K::Parameter { parameter }, unit, mode, neutral);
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
                let mode = Contribution::bone(channel);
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
