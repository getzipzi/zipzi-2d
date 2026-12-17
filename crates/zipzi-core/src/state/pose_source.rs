//! Visibility groups own ordered selection ports. Link applications consume
//! the final group outputs in a second pass, including cross-group links.
use super::*;
use crate::function::{
    Application, Call, Composite, ControlDomain, Domain, Driver, Export, FunctionDef,
    FunctionGraph, Input, Instance, PoseGroupDef, PosePort, Stage, StageBinding, Target,
};

#[derive(Debug, PartialEq)]
pub(crate) struct PoseSource {
    pub(super) binding: StageBinding,
    pub(super) file_type: Option<String>,
    fade_in: Option<f32>,
    pub(super) extensions: BTreeMap<String, serde_json::Value>,
    pub(super) opaque_source_ids: Option<BTreeMap<String, String>>,
    pub(super) opaque_source_content_hash: Option<String>,
    pub(super) groups: Vec<Arc<PoseCall>>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct PoseCall {
    pub(super) name: String,
    pub(super) call: Call,
    pub(super) definition: Arc<PoseGroupDef>,
    pub(super) applications: Vec<Application>,
}

impl PoseCall {
    fn new(root: &str, group: &PoseGroup) -> Self {
        let mut call = Call {
            id: group.id.clone(),
            function_id: format!("{root}/group/{}", group.id),
            ..Default::default()
        };
        let mut applications = vec![];
        let entries = group
            .entries
            .iter()
            .map(|entry| {
                call.arguments
                    .insert(entry.id.clone(), entry.id.clone().into());
                applications.push(Application {
                    id: entry.id.clone(),
                    output_id: entry.id.clone(),
                    rotation_weight: None,
                    control: None,
                    target: Target::Pose {
                        part: entry.part.clone(),
                    },
                });
                for link in entry.links.iter().flatten() {
                    applications.push(Application {
                        id: link.id.clone(),
                        output_id: entry.id.clone(),
                        rotation_weight: None,
                        control: None,
                        target: Target::PoseLink {
                            part: link.target.clone(),
                        },
                    });
                }
                PosePort {
                    id: entry.id.clone(),
                    has_links: entry.links.is_some(),
                    extensions: entry.extensions.clone(),
                }
            })
            .collect();
        Self {
            name: group.name.clone(),
            call,
            definition: Arc::new(PoseGroupDef { entries }),
            applications,
        }
    }

    fn project(&self) -> PoseGroup {
        let mut apps = self.applications.iter().peekable();
        let entries = self
            .definition
            .entries
            .iter()
            .map(|port| {
                let Target::Pose { part } = &apps.next().unwrap().target else {
                    unreachable!()
                };
                let links = port.has_links.then(|| {
                    let mut links = Vec::new();
                    while let Some(a) = apps.next_if(|a| a.output_id == port.id) {
                        let Target::PoseLink { part } = &a.target else {
                            unreachable!()
                        };
                        links.push(PoseLink {
                            id: a.id.clone(),
                            target: part.clone(),
                        });
                    }
                    links.into()
                });
                PoseEntry {
                    id: port.id.clone(),
                    part: part.clone(),
                    links,
                    extensions: port.extensions.clone(),
                }
            })
            .collect();
        PoseGroup {
            id: self.call.id.clone(),
            name: self.name.clone(),
            entries,
        }
    }
}

impl FunctionPayload for Option<Arc<PoseAsset>> {
    type Source = Option<PoseSource>;
    const KEEP_SHARED_VIEW: bool = true;
    type Layout = Option<Arc<Self::Source>>;
    fn into_source(self, previous: Self::Layout) -> Self::Source {
        let asset = Arc::unwrap_or_clone(self?);
        let instance_id = format!("pose/{}", asset.id);
        let old: HashMap<_, _> = previous
            .as_deref()
            .and_then(Option::as_ref)
            .into_iter()
            .flat_map(|s| &s.groups)
            .map(|g| (g.call.id.as_str(), g))
            .collect();
        let groups = asset
            .groups
            .iter()
            .map(|group| {
                let next = PoseCall::new(&instance_id, group);
                if let Some(old) = old.get(group.id.as_str()) {
                    if old.as_ref() == &next {
                        return Arc::clone(old);
                    }
                }
                Arc::new(next)
            })
            .collect();
        Some(PoseSource {
            binding: StageBinding {
                owner: asset.id,
                phase: Stage::Pose,
                instance_id,
            },
            groups,
            fade_in: asset.fade_in,
            file_type: asset.file_type,
            extensions: asset.extensions,
            opaque_source_ids: asset.opaque_source_ids,
            opaque_source_content_hash: asset.opaque_source_content_hash,
        })
    }
    fn project(source: &Self::Source) -> Self {
        let source = source.as_ref()?;
        Some(Arc::new(PoseAsset {
            id: source.binding.owner.clone(),
            fade_in: source.fade_in,
            file_type: source.file_type.clone(),
            extensions: source.extensions.clone(),
            groups: source.groups.iter().map(|g| g.project()).collect(),
            opaque_source_ids: source.opaque_source_ids.clone(),
            opaque_source_content_hash: source.opaque_source_content_hash.clone(),
        }))
    }
}

impl DocumentState {
    pub fn pose_binding(&self) -> Option<&StageBinding> {
        Some(&self.content.pose.source()?.as_ref()?.binding)
    }

    pub(super) fn append_pose(&self, graph: &mut FunctionGraph) -> Result<(), Status> {
        let Some(source) = self.content.pose.source().and_then(Option::as_ref) else {
            return Ok(());
        };
        let id = &source.binding.instance_id;
        let mut body = Composite::default();
        let mut instance = Instance {
            function_id: id.clone(),
            drivers: Default::default(),
            applications: Vec::new(),
        };
        let mut links = Vec::new();
        for group in &source.groups {
            let call = &group.call;
            let key = &call.function_id;
            if graph
                .functions
                .insert(
                    key.clone(),
                    FunctionDef::PoseGroup(group.definition.clone()),
                )
                .is_some()
            {
                return Err(Status::error("CONFLICTING_FUNCTION", key));
            }
            body.calls.push(call.clone());
            for app in &group.applications {
                let Target::Pose { part } = &app.target else {
                    links.push(app.clone());
                    continue;
                };
                let row = &app.id;
                let parameter = match part {
                    PosePartRef::Resolved { part_id } => self
                        .part(part_id)
                        .and_then(|p| self.parameter_by_runtime_id(&p.runtime_id)),
                    _ => None,
                };
                let domain = parameter.map(ControlDomain::from).unwrap_or(ControlDomain {
                    minimum: 0.,
                    maximum: 1.,
                    default_value: 0.,
                    decimal_places: 2,
                    repeat: false,
                });
                body.inputs.push(Input {
                    id: row.clone(),
                    name: parameter.map_or_else(|| row.clone(), |p| p.name.clone()),
                    domain: Domain::Control(domain),
                });
                instance.drivers.insert(
                    row.clone(),
                    Driver::PoseControl {
                        part: part.clone(),
                        parameter: parameter.map(|p| p.id.clone()),
                    },
                );
                body.outputs.push(Export {
                    id: row.clone(),
                    call_id: call.id.clone(),
                    output_id: row.clone(),
                });
                instance.applications.push(app.clone());
            }
        }
        instance.applications.extend(links);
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
