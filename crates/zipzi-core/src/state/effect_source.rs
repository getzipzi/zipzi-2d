//! Model3 keeps registration, optional fields and extension order. Motion
//! effect groups own ordered applications addressed by reference-entry ID.
use super::*;
use crate::function::{
    Application, Argument, AutoEyeBlinkDef, Call, Composite, ControlDomain, Domain, Driver, Export,
    FunctionDef, FunctionGraph, Input, Instance, ScalarMapping, Stage, StageBinding, Target,
};

#[derive(Debug, PartialEq)]
pub(crate) struct ModelSettingsSource {
    pub(super) registration: Model3Settings,
    pub(super) effects: Vec<Effect>,
}

#[derive(Debug, PartialEq)]
pub struct Effect {
    pub binding: StageBinding,
    pub mapping: ScalarMapping,
    pub applications: Vec<Application>,
}

impl Effect {
    pub fn name(&self) -> &'static str {
        match self.mapping {
            ScalarMapping::EyeBlink => "EyeBlink",
            ScalarMapping::Cursor { .. }
            | ScalarMapping::Breath
            | ScalarMapping::Periodic { .. } => unreachable!(),
            ScalarMapping::LipSync => "LipSync",
        }
    }
    pub fn members(&self) -> impl Iterator<Item = (&str, &str)> {
        self.resolved_members(zipzi_contract::document::MOTION_EFFECT_MEMBER_LIMIT)
    }
    pub fn all_members(&self) -> impl Iterator<Item = (&str, &str)> {
        self.resolved_members(usize::MAX)
    }
    fn resolved_members(&self, limit: usize) -> impl Iterator<Item = (&str, &str)> {
        self.applications.iter().take(limit).filter_map(|a| {
            let Target::EffectMember { member } = &a.target else {
                return None;
            };
            Some((a.id.as_str(), member.object_id()?))
        })
    }
    pub fn apply(&self, base: f32, effect: f32) -> f32 {
        self.mapping
            .sample(|port| if port == "base" { base } else { effect })
    }
}

impl FunctionPayload for Model3Settings {
    type Source = ModelSettingsSource;
    type Layout = Option<Arc<Self::Source>>;
    fn into_source(mut self, _: Self::Layout) -> Self::Source {
        let mut effects = vec![];
        for g in self.groups.iter_mut().flatten() {
            let mapping = match g.name.as_str() {
                "EyeBlink" => ScalarMapping::EyeBlink,
                "LipSync" => ScalarMapping::LipSync,
                _ => continue,
            };
            let binding = StageBinding {
                owner: g.id.clone(),
                phase: Stage::MotionEffect,
                instance_id: format!("effect/{}", g.id),
            };
            let applications = std::mem::take(&mut g.parameters)
                .into_iter()
                .map(|e| Application {
                    id: e.id,
                    output_id: "value".into(),
                    weight: None,
                    target: Target::EffectMember { member: e.target },
                })
                .collect();
            effects.push(Effect {
                binding,
                mapping,
                applications,
            });
        }
        ModelSettingsSource {
            registration: self,
            effects,
        }
    }
    fn project(source: &Self::Source) -> Self {
        let mut settings = source.registration.clone();
        for group in settings.groups.iter_mut().flatten() {
            if let Some(effect) = source.effects.iter().find(|v| v.binding.owner == group.id) {
                group.parameters = effect
                    .applications
                    .iter()
                    .map(|a| {
                        let Target::EffectMember { member } = &a.target else {
                            unreachable!()
                        };
                        ReferenceEntry {
                            id: a.id.clone(),
                            target: member.clone(),
                        }
                    })
                    .collect();
            }
        }
        settings
    }
}

impl DocumentState {
    pub fn effects(&self) -> impl Iterator<Item = &Effect> {
        self.content
            .model3_settings
            .source()
            .into_iter()
            .flat_map(|s| &s.effects)
    }
    pub fn motion_effect(&self, name: &str) -> Option<&Effect> {
        self.effects().find(|v| v.name() == name)
    }
    pub fn blink_binding(&self) -> Option<StageBinding> {
        Some(StageBinding {
            owner: self.motion_effect("EyeBlink")?.binding.owner.clone(),
            instance_id: "interactive/eye_blink".into(),
            phase: Stage::AutoEyeBlink,
        })
    }
    pub(super) fn append_effects(
        &self,
        graph: &mut FunctionGraph,
        storage: bool,
    ) -> Result<(), Status> {
        if let Some(binding) = self.blink_binding().filter(|_| !storage) {
            let id = binding.instance_id;
            let leaf = format!("{id}/generator");
            let body = Composite {
                inputs: vec![],
                calls: vec![Call {
                    id: "sample".into(),
                    function_id: leaf.clone(),
                    ..Default::default()
                }],
                outputs: vec![Export {
                    id: "value".into(),
                    call_id: "sample".into(),
                    output_id: "value".into(),
                }],
            };
            let instance = Instance {
                mix_modes: Default::default(),
                function_id: id.clone(),
                drivers: Default::default(),
                applications: self.motion_effect("EyeBlink").unwrap().applications.clone(),
            };
            if graph
                .functions
                .insert(
                    leaf,
                    FunctionDef::AutoEyeBlink(
                        self.editor_state()
                            .blink_timing
                            .unwrap_or(AutoEyeBlinkDef::STANDARD),
                    ),
                )
                .is_some()
                || graph
                    .functions
                    .insert(id.clone(), FunctionDef::Composite(body))
                    .is_some()
                || graph.instances.insert(id.clone(), instance).is_some()
            {
                return Err(Status::error("CONFLICTING_FUNCTION", id));
            }
        }
        for effect in self.effects() {
            let id = &effect.binding.instance_id;
            let mapping = format!("{id}/mix");
            let mut body = Composite::default();
            let mut instance = Instance {
                mix_modes: Default::default(),
                function_id: id.clone(),
                drivers: Default::default(),
                applications: effect.applications.clone(),
            };
            let mut call = Call {
                id: effect.binding.owner.clone(),
                function_id: mapping.clone(),
                ..Default::default()
            };
            for &port in effect.mapping.inputs() {
                let driver = if port == "base" {
                    Driver::KeyedValue
                } else {
                    Driver::MotionEffect {
                        group: effect.binding.owner.clone(),
                    }
                };
                body.inputs.push(Input {
                    id: port.into(),
                    name: port.into(),
                    domain: Domain::Control(ControlDomain {
                        minimum: -f32::MAX / 2.,
                        maximum: f32::MAX / 2.,
                        default_value: 0.,
                        decimal_places: 4,
                        repeat: false,
                    }),
                });
                instance.drivers.insert(port.into(), driver);
                call.arguments
                    .insert(port.into(), Argument::Input(port.into()));
            }
            body.outputs.push(Export {
                id: "value".into(),
                call_id: call.id.clone(),
                output_id: "value".into(),
            });
            body.calls.push(call);
            if graph
                .functions
                .insert(mapping, FunctionDef::Mapping(effect.mapping))
                .is_some()
                || graph
                    .functions
                    .insert(id.clone(), FunctionDef::Composite(body))
                    .is_some()
                || graph.instances.insert(id.clone(), instance).is_some()
            {
                return Err(Status::error("CONFLICTING_FUNCTION", id));
            }
        }
        Ok(())
    }
}
