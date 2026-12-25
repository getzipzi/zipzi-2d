//! One ordered solver call per group. Inputs bind the parameter workspace at
//! the call site. The particle chain is independent of its character targets.
use super::*;
use crate::function::{
    physics_instance, Application, Call, Composite, ControlDomain, Domain, Driver, Export,
    FunctionDef, FunctionGraph, Input, Instance, PhysicsPort, PhysicsRig, Stage, StageBinding,
    Target,
};
use std::collections::HashMap;

#[derive(Debug, PartialEq)]
pub(crate) struct PhysicsSource {
    pub(super) binding: StageBinding,
    pub(super) meta: crate::physics::PhysicsMeta,
    version: u32,
    pub(super) extensions: BTreeMap<String, serde_json::Value>,
    pub(super) opaque_source_ids: Option<BTreeMap<String, String>>,
    pub(super) opaque_source_content_hash: Option<String>,
    pub(super) groups: Vec<Arc<FunctionRecord<PhysicsSetting>>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PhysicsCall {
    pub(super) call: Call,
    pub(super) rig: Arc<PhysicsRig>,
    // Local node identities are distinct even when configuration is shared.
    pub(super) owner: Option<String>,
    pub(super) node_ids: Vec<String>,
    pub(super) drivers: BTreeMap<String, Driver>,
    pub(super) applications: Vec<Application>,
    pub(super) external_id: String,
    pub(super) extensions: BTreeMap<String, serde_json::Value>,
    enabled: bool,
}

impl FunctionPayload for PhysicsSetting {
    type Source = PhysicsCall;
    type Layout = String;
    fn into_source(self, root: String) -> PhysicsCall {
        let mut call = Call {
            id: self.id.clone(),
            function_id: format!("{root}/rig/{}", self.id),
            ..Default::default()
        };
        let mut drivers = BTreeMap::new();
        let inputs = self
            .inputs
            .into_iter()
            .map(|row| {
                call.arguments.insert(row.id.clone(), row.id.clone().into());
                drivers.insert(
                    row.id.clone(),
                    Driver::PhysicsInput {
                        source: row.source,
                        reference_extensions: row.reference_extensions,
                    },
                );
                PhysicsPort {
                    id: row.id,
                    weight: row.weight,
                    axis: row.kind,
                    reflect: row.reflect,
                    extensions: row.extensions,
                }
            })
            .collect();
        let applications = self
            .outputs
            .into_iter()
            .map(|row| Application {
                id: row.id.clone(),
                output_id: row.id.clone(),
                weight: None,
                target: Target::Physics { mapping: row },
            })
            .collect();
        PhysicsCall {
            call,
            drivers,
            applications,
            external_id: self.external_id,
            extensions: self.extensions,
            enabled: self.enabled,
            owner: None,
            node_ids: Vec::new(),
            rig: Arc::new(PhysicsRig {
                inputs,
                nodes: self.vertices,
                normalization: self.normalization,
            }),
        }
    }

    fn project(source: &PhysicsCall) -> Self {
        let inputs = source
            .rig
            .inputs
            .iter()
            .map(|port| {
                let id = source.call.arguments[&port.id]
                    .input()
                    .expect("workspace binding");
                let Driver::PhysicsInput {
                    source,
                    reference_extensions,
                } = &source.drivers[id]
                else {
                    unreachable!()
                };
                PhysicsInput {
                    id: id.into(),
                    source: source.clone(),
                    reference_extensions: reference_extensions.clone(),
                    weight: port.weight,
                    kind: port.axis,
                    reflect: port.reflect,
                    extensions: port.extensions.clone(),
                }
            })
            .collect();
        let outputs = source
            .applications
            .iter()
            .map(|a| {
                let Target::Physics { mapping } = &a.target else {
                    unreachable!()
                };
                mapping.clone()
            })
            .collect();
        PhysicsSetting {
            id: source.call.id.clone(),
            inputs,
            outputs,
            vertices: {
                let mut nodes = source.rig.nodes.clone();
                for (node, local) in nodes.iter_mut().zip(&source.node_ids) {
                    node.id.clone_from(local);
                }
                nodes
            },
            normalization: source.rig.normalization.clone(),
            external_id: source.external_id.clone(),
            extensions: source.extensions.clone(),
            enabled: source.enabled,
        }
    }
}

impl FunctionPayload for Option<Arc<PhysicsAsset>> {
    type Source = Option<PhysicsSource>;
    type Layout = Option<Arc<Self::Source>>;
    fn into_source(self, previous: Self::Layout) -> Self::Source {
        let asset = Arc::unwrap_or_clone(self?);
        let instance_id = physics_instance(&asset.id);
        let old: HashMap<_, _> = previous
            .as_deref()
            .and_then(Option::as_ref)
            .filter(|s| s.binding.owner == asset.id)
            .into_iter()
            .flat_map(|s| &s.groups)
            .map(|g| (g.source().unwrap().call.id.as_str(), g))
            .collect();
        let groups = asset
            .data
            .settings
            .into_iter()
            .map(|group| {
                if let Some(existing) = old.get(group.id.as_str()) {
                    if Arc::ptr_eq(existing.view(), &group) || existing.view() == &group {
                        return Arc::clone(existing);
                    }
                }
                Arc::new(FunctionRecord::publish(group, instance_id.clone()))
            })
            .collect();
        Some(PhysicsSource {
            binding: StageBinding {
                owner: asset.id,
                phase: Stage::Physics,
                instance_id,
            },
            meta: asset.data.meta,
            version: asset.data.version,
            extensions: asset.data.extensions,
            groups,
            opaque_source_ids: asset.opaque_source_ids,
            opaque_source_content_hash: asset.opaque_source_content_hash,
        })
    }
    fn project(source: &Self::Source) -> Self {
        let source = source.as_ref()?;
        Some(Arc::new(PhysicsAsset {
            id: source.binding.owner.clone(),
            data: PhysicsDefinition {
                version: source.version,
                meta: source.meta.clone(),
                extensions: source.extensions.clone(),
                settings: source.groups.iter().map(|g| g.view().clone()).collect(),
            },
            opaque_source_ids: source.opaque_source_ids.clone(),
            opaque_source_content_hash: source.opaque_source_content_hash.clone(),
        }))
    }
}

mod sharing;
impl DocumentState {
    pub fn physics_binding(&self) -> Option<&StageBinding> {
        Some(&self.content.physics.source()?.as_ref()?.binding)
    }

    pub(super) fn append_physics(&self, graph: &mut FunctionGraph) -> Result<(), Status> {
        let Some(source) = self.content.physics.source().and_then(Option::as_ref) else {
            return Ok(());
        };
        let id = &source.binding.instance_id;
        let mut body = Composite::default();
        let mut instance = Instance {
            mix_modes: Default::default(),
            function_id: id.clone(),
            drivers: Default::default(),
            applications: Vec::new(),
        };
        let mut emitted = std::collections::HashSet::new();
        for group in &source.groups {
            let use_site = group.source().unwrap();
            let call = &use_site.call;
            let key = &call.function_id;
            if emitted.insert(key)
                && graph
                    .functions
                    .insert(key.clone(), FunctionDef::PhysicsRig(use_site.rig.clone()))
                    .is_some()
            {
                return Err(Status::error("CONFLICTING_FUNCTION", key));
            }
            body.calls.push(call.clone());
            for port in &use_site.rig.inputs {
                let row = call.arguments[&port.id].input().unwrap();
                let driver = &use_site.drivers[row];
                let Driver::PhysicsInput { source, .. } = driver else {
                    unreachable!()
                };
                let parameter = source.parameter_id().and_then(|id| self.parameter(id));
                let domain = parameter.map(ControlDomain::from).unwrap_or(ControlDomain {
                    minimum: -1.,
                    maximum: 1.,
                    default_value: 0.,
                    decimal_places: 2,
                    repeat: false,
                });
                body.inputs.push(Input {
                    id: row.into(),
                    name: parameter.map_or_else(|| row.to_owned(), |p| p.name.clone()),
                    domain: Domain::Control(domain),
                });
                instance.drivers.insert(row.into(), driver.clone());
            }
            for app in &use_site.applications {
                let Target::Physics { mapping } = &app.target else {
                    unreachable!()
                };
                body.outputs.push(Export {
                    id: app.output_id.clone(),
                    call_id: call.id.clone(),
                    output_id: if use_site.owner.is_none() {
                        mapping.node_id.clone()
                    } else {
                        let index = use_site
                            .node_ids
                            .iter()
                            .position(|id| id == &mapping.node_id)
                            .ok_or_else(|| {
                                Status::error("INVALID_PHYSICS_NODE", &mapping.node_id)
                            })?;
                        use_site.rig.nodes[index].id.clone()
                    },
                });
                instance.applications.push(app.clone());
            }
        }
        if graph
            .functions
            .insert(id.clone(), FunctionDef::Composite(body))
            .is_some()
            || graph.instances.insert(id.clone(), instance).is_some()
        {
            return Err(Status::error("CONFLICTING_FUNCTION", id));
        }
        Ok(())
    }
}
