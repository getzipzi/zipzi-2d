//! Resolve an authoring address against one frozen document. Capability
//! queries and the committing command lower to the same concrete edits.
use super::*;
use crate::state::DocumentState;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadPosition {
    Local,
    Control,
    Constraint,
    Physics,
    BoneBase,
    SceneLocal,
    Model,
    MeshLocal,
    SlotColor,
}
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DisconnectPolicy {
    Replace,
    RestoreSource,
    FullWeight,
    Setup,
    RemoveApplication,
}

#[derive(Debug, Clone, Serialize)]
pub struct PropertySlot {
    pub address: PropertyAddress,
    pub unit: Unit,
    pub domain: Option<Domain>,
    pub read_at: ReadPosition,
    pub current: Option<FunctionValue>,
    pub before_mapping: Option<FunctionValue>,
    pub setup: Option<f32>,
    pub disconnect: DisconnectPolicy,
    pub application: Option<String>,
    pub tracks: Vec<String>,
    #[serde(skip)]
    binding: Option<FunctionBinding>,
    #[serde(skip)]
    weight: Option<FunctionValue>,
}

fn full() -> FunctionValue {
    FunctionValue::Constant {
        unit: Unit::Weight,
        value: 1.,
    }
}

impl PropertySlot {
    pub fn owner(&self) -> &str {
        match &self.address {
            PropertyAddress::Argument { owner, .. } => owner,
            _ => CHARACTER_INSTANCE,
        }
    }

    /// The generated commands carry their own local IDs. An editor can
    /// stage these exact edits, show the new records and publish once.
    pub fn edits(&self, source: Option<FunctionValue>) -> Result<Vec<FunctionEdit>, Status> {
        let Some(source) = source else {
            let invalid = || Status::error("INVALID_PROPERTY_ADDRESS", self.owner());
            let edit = match self.disconnect {
                DisconnectPolicy::Replace => {
                    return Err(Status::error("FUNCTION_SOURCE_REQUIRED", self.owner()))
                }
                DisconnectPolicy::RestoreSource => self
                    .binding
                    .as_ref()
                    .ok_or_else(invalid)?
                    .connect(self.before_mapping.clone().ok_or_else(invalid)?),
                DisconnectPolicy::FullWeight => {
                    self.binding.as_ref().ok_or_else(invalid)?.connect(full())
                }
                DisconnectPolicy::Setup
                    if matches!(
                        self.address,
                        PropertyAddress::State {
                            key: PropertyKey::SlotColor { .. },
                            ..
                        }
                    ) =>
                {
                    let PropertyAddress::State {
                        key: PropertyKey::SlotColor { slot, channel },
                        ..
                    } = &self.address
                    else {
                        unreachable!()
                    };
                    FunctionEdit::SetSlotColor {
                        slot: slot.clone(),
                        channel: *channel,
                        source: None,
                    }
                }
                DisconnectPolicy::Setup => {
                    let PropertyAddress::State {
                        key:
                            PropertyKey::Constraint {
                                constraint,
                                channel,
                            },
                        ..
                    } = &self.address
                    else {
                        return Err(invalid());
                    };
                    FunctionEdit::SetConstraintInput {
                        constraint: constraint.clone(),
                        channel: *channel,
                        source: None,
                    }
                }
                DisconnectPolicy::RemoveApplication
                    if matches!(
                        self.address,
                        PropertyAddress::State {
                            key: PropertyKey::Bone { .. },
                            ..
                        }
                    ) =>
                {
                    FunctionEdit::RemoveBone {
                        id: self.application.clone().ok_or_else(invalid)?,
                    }
                }
                DisconnectPolicy::RemoveApplication
                    if matches!(
                        self.address,
                        PropertyAddress::State {
                            key: PropertyKey::MeshAppearance { .. },
                            ..
                        }
                    ) =>
                {
                    FunctionEdit::RemoveMeshAppearance {
                        id: self.application.clone().ok_or_else(invalid)?,
                    }
                }
                DisconnectPolicy::RemoveApplication if matches!(&self.address,PropertyAddress::State{key,..} if key.is_scene_output()) =>
                {
                    let PropertyAddress::State { key, .. } = &self.address else {
                        unreachable!()
                    };
                    FunctionEdit::SetSceneScalar {
                        key: key.clone(),
                        source: None,
                    }
                }
                DisconnectPolicy::RemoveApplication => FunctionEdit::RemoveControl {
                    id: self.application.clone().ok_or_else(|| {
                        Status::error("MISSING_CONTROL_APPLICATION", self.owner())
                    })?,
                },
            };
            return Ok(vec![edit]);
        };
        if let FunctionValue::Constant { unit, value } = &source {
            if *unit != self.unit {
                return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", self.owner()));
            }
            if !unit.accepts(*value) {
                return Err(Status::error("INVALID_FUNCTION_CONSTANT", self.owner()));
            }
        }
        if let Some(binding) = &self.binding {
            return Ok(vec![binding.connect(source)]);
        }
        let mut edits = vec![];
        let unit = self.unit;
        let (call, output) = match source {
            FunctionValue::Output { call, output } => (call, output),
            value => {
                let (operation, arguments) = match value {
                    FunctionValue::Constant { value, .. } => {
                        (ScalarOp::Constant { unit, value }, vec![])
                    }
                    FunctionValue::Input { .. } if unit == Unit::Control => (
                        ScalarOp::Identity { unit },
                        vec![FunctionArgument {
                            port: "x".into(),
                            value,
                        }],
                    ),
                    _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", self.owner())),
                };
                let id = uuid::Uuid::new_v4().to_string();
                edits.push(FunctionEdit::AddScalarOp {
                    owner: self.owner().into(),
                    id: id.clone(),
                    function: uuid::Uuid::new_v4().to_string(),
                    operation,
                    arguments,
                });
                (id, ScalarOp::OUTPUT.to_owned())
            }
        };
        let edit = match &self.address {
            PropertyAddress::State { key, .. } if key.is_scene_output() => {
                FunctionEdit::SetSceneScalar {
                    key: key.clone(),
                    source: Some(FunctionOutput { call, output }),
                }
            }
            PropertyAddress::State {
                key: PropertyKey::SlotColor { slot, channel },
                ..
            } => FunctionEdit::SetSlotColor {
                slot: slot.clone(),
                channel: *channel,
                source: Some(FunctionOutput { call, output }),
            },
            PropertyAddress::State {
                key: PropertyKey::MeshAppearance { mesh, channel },
                ..
            } => FunctionEdit::ApplyMeshAppearance {
                id: self
                    .application
                    .clone()
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                mesh: mesh.clone(),
                channel: *channel,
                call,
                output,
            },
            PropertyAddress::State {
                key: PropertyKey::Bone { bone, channel },
                ..
            } => FunctionEdit::ApplyBone {
                channel: *channel,
                id: self
                    .application
                    .clone()
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                call,
                output,
                bone: bone.clone(),
                weight: self.weight.clone().unwrap_or_else(full),
            },
            PropertyAddress::State {
                key: PropertyKey::Parameter { parameter },
                blend: Some(blend),
                ..
            } => FunctionEdit::ApplyControl {
                id: self
                    .application
                    .clone()
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                call,
                output,
                parameter: parameter.clone(),
                blend: *blend,
                weight: self.weight.clone().unwrap_or_else(full),
            },
            PropertyAddress::State {
                key:
                    PropertyKey::Constraint {
                        constraint,
                        channel,
                    },
                ..
            } => FunctionEdit::SetConstraintInput {
                constraint: constraint.clone(),
                channel: *channel,
                source: Some(FunctionOutput { call, output }),
            },
            _ => return Err(Status::error("INVALID_PROPERTY_ADDRESS", self.owner())),
        };
        edits.push(edit);
        Ok(edits)
    }
}

impl DocumentState {
    pub fn property_slot(&self, address: &PropertyAddress) -> Result<PropertySlot, Status> {
        self.resolve_property(self.function_snapshot()?.as_ref(), address)
    }
    pub(super) fn resolve_property(
        &self,
        p: &FunctionProgram,
        address: &PropertyAddress,
    ) -> Result<PropertySlot, Status> {
        if let PropertyAddress::State {
            key: PropertyKey::PartOpacity { part },
            application,
            blend: None,
        } = address
        {
            self.part(part)
                .ok_or_else(|| Status::error("MISSING_PART", part))?;
            let parameter = self
                .real_parameter_for_part(part)
                .ok_or_else(|| Status::error("POSE_PLAYBACK_REQUIRED", part))?;
            self.builder().authoring_unlocked(part)?;
            if application.is_none()
                && p.instances().get(CHARACTER_INSTANCE).is_some_and(|i| {
                    i.applications
                        .iter()
                        .any(|a| a.target.control_id() == Some(&parameter.id))
                })
            {
                return Err(Status::error("BINDING_CONFLICT", part));
            }
            return self.resolve_property(
                p,
                &PropertyAddress::State {
                    key: PropertyKey::Parameter {
                        parameter: parameter.id.clone(),
                    },
                    application: application.clone(),
                    blend: Some(crate::document::ExpressionBlend::Overwrite),
                },
            );
        }
        let mut slot = PropertySlot {
            address: address.clone(),
            unit: Unit::Control,
            domain: None,
            read_at: ReadPosition::Local,
            current: None,
            before_mapping: None,
            setup: None,
            disconnect: DisconnectPolicy::Replace,
            application: None,
            tracks: vec![],
            binding: None,
            weight: None,
        };
        let actor = || {
            p.instances()
                .get(CHARACTER_INSTANCE)
                .ok_or_else(|| Status::error("MISSING_INSTANCE", CHARACTER_INSTANCE))
        };
        let value = |app: &Application| -> Result<FunctionValue, Status> {
            let Some(FunctionDef::Composite(c)) = p.definition(CHARACTER_INSTANCE) else {
                return Err(Status::error("MISSING_COMPOSITE", CHARACTER_INSTANCE));
            };
            let output = c
                .outputs
                .iter()
                .find(|e| e.id == app.output_id)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &app.output_id))?;
            Ok(FunctionValue::Output {
                call: output.call_id.clone(),
                output: output.output_id.clone(),
            })
        };
        match address {
            PropertyAddress::Argument { owner, call, port } => {
                slot.binding = Some(p.argument_binding(owner, call, port)?);
                let callee = p.definition_at(owner, std::slice::from_ref(call))?;
                slot.domain = match p.definition(callee) {
                    Some(FunctionDef::Composite(body)) => {
                        body.inputs.iter().find(|i| i.id == *port).map(|i| i.domain)
                    }
                    Some(FunctionDef::Curve(curve)) => curve.signature.map(|s| s.domain),
                    _ => None,
                };
            }
            PropertyAddress::State {
                key: PropertyKey::Bone { bone, channel },
                application,
                blend: None,
            } => {
                self.bone(bone)
                    .ok_or_else(|| Status::error("MISSING_BONE", bone))?;
                if application.is_none()
                    && *channel != crate::skeleton::BoneChannel::Rotation
                    && actor()?
                        .applications
                        .iter()
                        .any(|a| a.bone_channel() == Some((bone.as_str(), *channel)))
                {
                    return Err(Status::error("BINDING_CONFLICT", bone));
                }
                slot.unit = channel.unit();
                slot.setup = Some(channel.neutral());
                slot.read_at = ReadPosition::BoneBase;
                slot.disconnect = DisconnectPolicy::RemoveApplication;
                if let Some(id) = application {
                    let app = actor()?
                        .applications
                        .iter()
                        .find(|a| {
                            a.id == *id && a.bone_channel() == Some((bone.as_str(), *channel))
                        })
                        .ok_or_else(|| Status::error("MISSING_BONE_APPLICATION", id))?;
                    slot.application = Some(id.clone());
                    slot.current = Some(value(app)?);
                    slot.weight = app.weight().map(Into::into);
                }
            }
            PropertyAddress::State {
                key: PropertyKey::MeshAppearance { mesh, channel },
                application,
                blend: None,
            } => {
                self.mesh(mesh)
                    .ok_or_else(|| Status::error("MISSING_MESH", mesh))?;
                slot.unit = Unit::Ratio;
                slot.setup = Some(0.);
                slot.read_at = ReadPosition::MeshLocal;
                slot.disconnect = DisconnectPolicy::RemoveApplication;
                let existing = actor()?
                    .applications
                    .iter()
                    .find(|a| a.mesh_appearance() == Some((mesh.as_str(), *channel)));
                match (application, existing) {
                    (Some(id), Some(a)) if *id == a.id => {
                        slot.application = Some(id.clone());
                        slot.current = Some(value(a)?);
                    }
                    (Some(id), _) => {
                        return Err(Status::error("MISSING_APPEARANCE_APPLICATION", id))
                    }
                    (None, Some(_)) => return Err(Status::error("BINDING_CONFLICT", mesh)),
                    _ => {}
                }
            }
            PropertyAddress::State {
                key: PropertyKey::SlotColor { slot: id, channel },
                blend: None,
                ..
            } => {
                let target = self
                    .slot(id)
                    .ok_or_else(|| Status::error("MISSING_SLOT", id))?;
                if !channel.available(target) {
                    return Err(Status::error("UNSUPPORTED_SLOT_CHANNEL", id));
                }
                slot.read_at = ReadPosition::SlotColor;
                slot.disconnect = DisconnectPolicy::Setup;
                slot.unit = Unit::Weight;
                slot.setup = Some(channel.setup_value(target));
                let address = Some((id.as_str(), *channel));
                if let Some(app) = actor()?
                    .applications
                    .iter()
                    .find(|a| a.slot_color() == address)
                {
                    slot.application = Some(app.id.clone());
                    slot.current = Some(value(app)?);
                }
                slot.tracks =
                    self.motion_order()
                        .iter()
                        .filter(|motion| {
                            self.motion(motion)
                                .and_then(|m| m.skeletal.as_ref())
                                .is_some_and(|s| {
                                    s.channels.scalars.iter().any(|t| {
                                        t.target == *id && t.channel == channel.into_channel()
                                    })
                                })
                                || self
                                    .function_applications(motion)
                                    .any(|a| a.slot_color() == address)
                        })
                        .cloned()
                        .collect();
            }
            PropertyAddress::ApplicationWeight { application } => {
                slot.binding = Some(p.weight_binding(application)?);
                slot.application = Some(application.clone());
                slot.read_at = if actor()?
                    .applications
                    .iter()
                    .any(|a| a.id == *application && a.bone_channel().is_some())
                {
                    ReadPosition::BoneBase
                } else {
                    ReadPosition::Control
                };
                slot.disconnect = DisconnectPolicy::FullWeight;
                slot.setup = Some(1.);
            }
            PropertyAddress::State {
                key:
                    PropertyKey::Constraint {
                        constraint,
                        channel,
                    },
                blend: None,
                ..
            } => {
                let c = self
                    .skeletal_constraint(constraint)
                    .ok_or_else(|| Status::error("MISSING_CONSTRAINT", constraint))?;
                slot.unit = constraint_input_unit(c, *channel)
                    .ok_or_else(|| Status::error("UNSUPPORTED_CONSTRAINT_INPUT", constraint))?;
                slot.setup = c
                    .setup_channels()
                    .into_iter()
                    .find(|(ch, _)| ch == channel)
                    .map(|(_, v)| v);
                slot.read_at = if matches!(c.kind, crate::skeleton::ConstraintKind::Physics(_)) {
                    ReadPosition::Physics
                } else {
                    ReadPosition::Constraint
                };
                slot.disconnect = DisconnectPolicy::Setup;
                if let Some(app) = actor()?
                    .applications
                    .iter()
                    .find(|a| constraint_input(a) == Some((constraint.as_str(), *channel)))
                {
                    slot.application = Some(app.id.clone());
                    slot.current = Some(value(app)?);
                }
                slot.tracks = self
                    .motion_order()
                    .iter()
                    .filter(|id| {
                        self.motion(id).is_some_and(|m| {
                            m.skeletal.as_ref().is_some_and(|s| {
                                s.channels.scalars.iter().any(|t| {
                                    t.target == *constraint
                                        && t.channel
                                            == crate::skeleton::Channel::Constraint(*channel)
                                })
                            })
                        }) || self
                            .function_applications(id)
                            .any(|a| constraint_input(a) == Some((constraint.as_str(), *channel)))
                    })
                    .cloned()
                    .collect();
            }
            PropertyAddress::State {
                key: PropertyKey::Parameter { parameter },
                application,
                blend: Some(blend),
            } => {
                let param = self
                    .parameter(parameter)
                    .ok_or_else(|| Status::error("MISSING_PARAMETER", parameter))?;
                slot.setup = Some(param.default_value);
                slot.read_at = ReadPosition::Control;
                slot.unit = if *blend == crate::document::ExpressionBlend::Multiply {
                    Unit::Ratio
                } else {
                    Unit::Control
                };
                slot.disconnect = DisconnectPolicy::RemoveApplication;
                if let Some(id) = application {
                    let app = actor()?
                        .applications
                        .iter()
                        .find(|a| a.id == *id && a.target.control_id() == Some(parameter))
                        .ok_or_else(|| Status::error("MISSING_CONTROL_APPLICATION", id))?;
                    slot.application = Some(id.clone());
                    slot.current = Some(value(app)?);
                    slot.weight = app.weight().map(Into::into);
                }
            }
            PropertyAddress::State {
                key,
                application,
                blend: None,
            } if key.is_scene_output() => {
                if let Some(s) = key.scene_scalar() {
                    let object = key.object().unwrap();
                    if let Some(code) = crate::model_validation::motions::channel_error(
                        &crate::document::MotionTrackTarget::Property { key: key.clone() },
                        |_| false,
                        |id| self.part(id).is_some(),
                        |_| false,
                        |id| self.transform(id).map(|t| t.kind()),
                        |id| self.glue(id).is_some(),
                    ) {
                        return Err(Status::error(code, object));
                    }
                    slot.read_at = ReadPosition::SceneLocal;
                    slot.unit = s.unit;
                    slot.setup = Some(s.neutral);
                } else {
                    slot.read_at = ReadPosition::Model;
                    slot.setup = Some(1.);
                }
                slot.disconnect = DisconnectPolicy::RemoveApplication;
                if let Some(a) = actor()?
                    .applications
                    .iter()
                    .find(|a| matches!(&a.target,Target::Property{key:k,..} if k==key))
                {
                    if application.is_none() {
                        return Err(Status::error("BINDING_CONFLICT", self.id()));
                    }
                    slot.application = Some(a.id.clone());
                    slot.current = Some(value(a)?);
                }
            }
            PropertyAddress::State { .. } => {
                return Err(Status::error(
                    "INVALID_PROPERTY_ADDRESS",
                    CHARACTER_INSTANCE,
                ))
            }
        }
        if let PropertyAddress::State {
            application: Some(id),
            ..
        } = address
        {
            if slot.application.as_ref() != Some(id) {
                return Err(Status::error("MISSING_APPLICATION", id));
            }
        }
        if let Some(b) = &slot.binding {
            slot.unit = b.unit;
            slot.current = Some(b.current.clone());
            slot.before_mapping = b.before_mapping.clone();
            if slot.before_mapping.is_some() && matches!(address, PropertyAddress::Argument { .. })
            {
                slot.disconnect = DisconnectPolicy::RestoreSource;
            }
        }
        Ok(slot)
    }
}
