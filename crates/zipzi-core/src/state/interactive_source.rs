//! Authored preview targets are optional. Missing settings follow the
//! conventional runtime IDs without persisting an inferred registration.
use super::*;
use crate::function::{
    Application, Call, Composite, Domain, Driver, Export, FunctionDef, FunctionGraph, Input,
    Instance, ScalarMapping, Stage, StageBinding, Target,
};

#[derive(Debug, PartialEq)]
pub(crate) struct InteractiveSource {
    pub(super) preferences: EditorState,
    pub(super) breath: Option<Vec<Application>>,
    pub(super) cursor: Option<Vec<CursorUse>>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct CursorUse {
    pub(super) application: Application,
    binding: CursorPreviewBinding,
}

fn breath_application(parameter: String) -> Application {
    Application {
        id: parameter.clone(),
        target: Target::Breath { parameter },
        rotation_weight: None,
        control: None,
        output_id: "value".into(),
    }
}

impl FunctionPayload for EditorState {
    type Source = InteractiveSource;
    type Layout = Option<Arc<Self::Source>>;
    fn into_source(mut self, _: Self::Layout) -> Self::Source {
        let breath = self
            .breath_preview_parameters
            .take()
            .map(|ids| ids.into_iter().map(breath_application).collect());
        let cursor = self.cursor_preview_bindings.take().map(|bindings| {
            bindings
                .into_iter()
                .map(|(id, binding)| CursorUse {
                    application: cursor_application(id),
                    binding,
                })
                .collect()
        });
        InteractiveSource {
            cursor,
            preferences: self,
            breath,
        }
    }
    fn project(source: &Self::Source) -> Self {
        let mut state = source.preferences.clone();
        state.cursor_preview_bindings = source.cursor.as_ref().map(|uses| {
            uses.iter()
                .map(|u| {
                    let Target::Cursor { parameter } = &u.application.target else {
                        unreachable!()
                    };
                    (parameter.clone(), u.binding)
                })
                .collect()
        });
        state.breath_preview_parameters = source.breath.as_ref().map(|apps| {
            apps.iter()
                .map(|a| {
                    let Target::Breath { parameter } = &a.target else {
                        unreachable!()
                    };
                    parameter.clone()
                })
                .collect()
        });
        state
    }
}

fn cursor_application(parameter: String) -> Application {
    Application {
        id: parameter.clone(),
        target: Target::Cursor { parameter },
        rotation_weight: None,
        control: None,
        output_id: "value".into(),
    }
}

impl DocumentState {
    pub fn cursor_bindings(&self) -> BTreeMap<String, CursorPreviewBinding> {
        if let Some(bindings) = &self.editor_state().cursor_preview_bindings {
            return bindings.clone();
        }
        self.parameter_order()
            .iter()
            .filter_map(|id| {
                CursorPreviewBinding::standard(&self.parameter(id)?.runtime_id)
                    .map(|binding| (id.clone(), binding))
            })
            .collect()
    }

    pub fn cursor_mapping(&self, id: &str, binding: CursorPreviewBinding) -> Option<ScalarMapping> {
        Some(ScalarMapping::Cursor {
            domain: self.parameter(id)?.into(),
            influence_percent: binding.influence_percent,
            reversed: binding.reversed,
        })
    }

    pub fn cursor_binding(&self, id: &str) -> Option<StageBinding> {
        self.cursor_bindings()
            .contains_key(id)
            .then(|| StageBinding {
                owner: id.into(),
                phase: Stage::Cursor,
                instance_id: format!("interactive/cursor/{id}"),
            })
    }

    pub fn breath_mapping(&self) -> ScalarMapping {
        self.editor_state()
            .breath_preset
            .map_or(ScalarMapping::Breath, |preset| ScalarMapping::Periodic {
                preset,
            })
    }

    pub fn breath_binding(&self) -> Option<StageBinding> {
        (!self.breath_preview_parameters().is_empty()).then(|| StageBinding {
            owner: self.id().into(),
            phase: Stage::Breath,
            instance_id: "interactive/breath".into(),
        })
    }
    pub(super) fn append_interactive(
        &self,
        graph: &mut FunctionGraph,
        storage: bool,
    ) -> Result<(), Status> {
        let cursor = if storage {
            self.editor_state()
                .cursor_preview_bindings
                .clone()
                .unwrap_or_default()
        } else {
            self.cursor_bindings()
        };
        for (id, binding) in cursor {
            let Some(mapping) = self.cursor_mapping(&id, binding) else {
                continue;
            };
            let stage = StageBinding {
                owner: id.clone(),
                phase: Stage::Cursor,
                instance_id: format!("interactive/cursor/{id}"),
            };
            append_mapping(
                graph,
                stage,
                mapping,
                Input {
                    id: "axis".into(),
                    name: "Axis".into(),
                    domain: Domain::Control(crate::function::ControlDomain {
                        minimum: -1.,
                        maximum: 1.,
                        default_value: 0.,
                        decimal_places: 4,
                        repeat: false,
                    }),
                },
                Driver::Cursor { axis: binding.axis },
                vec![cursor_application(id)],
            )?;
        }
        if let Some(binding) = self
            .breath_binding()
            .filter(|_| !storage || self.editor_state().breath_preview_parameters.is_some())
        {
            let applications = self
                .content
                .editor_state
                .source()
                .and_then(|s| s.breath.clone())
                .unwrap_or_else(|| {
                    self.breath_preview_parameters()
                        .iter()
                        .cloned()
                        .map(breath_application)
                        .collect()
                });
            append_mapping(
                graph,
                binding,
                self.breath_mapping(),
                Input {
                    id: "time".into(),
                    name: "Time".into(),
                    domain: Domain::Seconds {
                        duration: f32::MAX,
                        fps: 60.,
                        restricted_beziers: false,
                    },
                },
                Driver::Clock { looping: false },
                applications,
            )?;
        }
        Ok(())
    }
}

fn append_mapping(
    graph: &mut FunctionGraph,
    binding: StageBinding,
    mapping: ScalarMapping,
    input: Input,
    driver: Driver,
    applications: Vec<Application>,
) -> Result<(), Status> {
    let id = binding.instance_id;
    let leaf = format!("{id}/mapping");
    let port = input.id.clone();
    let call = Call {
        id: "sample".into(),
        function_id: leaf.clone(),
        arguments: [(port.clone(), port.clone().into())].into(),
        weights: None,
    };
    let body = Composite {
        inputs: vec![input],
        calls: vec![call],
        outputs: vec![Export {
            id: "value".into(),
            call_id: "sample".into(),
            output_id: "value".into(),
        }],
    };
    let instance = Instance {
        function_id: id.clone(),
        drivers: [(port, driver)].into(),
        applications,
    };
    if graph
        .functions
        .insert(leaf, FunctionDef::Mapping(mapping))
        .is_some()
        || graph
            .functions
            .insert(id.clone(), FunctionDef::Composite(body))
            .is_some()
        || graph.instances.insert(id.clone(), instance).is_some()
    {
        return Err(Status::error("CONFLICTING_FUNCTION", id));
    }
    Ok(())
}
