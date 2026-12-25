//! Sampling domains and constraints are shared by call identity. Moving a
//! sample changes a single domain. Every consuming delta refers to the same
//! sample ID, and table edits are admitted together with those users.
use super::*;
use crate::function::{Call, DeltaGrid, SampleWeights, Target, WeightConstraint, WeightLinks};

#[derive(Debug, Clone, PartialEq)]
pub struct WeightFunction<F> {
    pub definition: F,
    pub call: Call,
}

fn weight_call<F>(
    previous: Option<&WeightFunction<F>>,
    kind: &str,
    id: String,
    parameter: String,
) -> Call {
    let mut arguments = BTreeMap::new();
    if !parameter.is_empty() {
        let port = previous
            .and_then(|f| f.call.arguments.keys().next())
            .cloned()
            .unwrap_or_else(|| "control".into());
        arguments.insert(port, parameter.into());
    }
    Call {
        function_id: previous
            .map_or_else(|| format!("{kind}/{id}"), |f| f.call.function_id.clone()),
        id,
        arguments,
        ..Default::default()
    }
}

impl FunctionPayload for BlendShapeKeyTable {
    type Layout = Option<Arc<Self::Source>>;
    type Source = WeightFunction<SampleWeights>;

    fn into_source(self, previous: Self::Layout) -> Self::Source {
        let call = weight_call(previous.as_deref(), "weights", self.id, self.parameter_id);
        let definition = SampleWeights {
            input_id: call.arguments.keys().next().cloned(),
            output_id: previous
                .as_ref()
                .map_or_else(|| "weights".into(), |f| f.definition.output_id.clone()),
            samples: self.samples,
            base_sample_id: self.base_sample_id,
        };
        WeightFunction { definition, call }
    }

    fn project(source: &Self::Source) -> Self {
        let domain = &source.definition;
        Self {
            id: source.call.id.clone(),
            parameter_id: domain
                .input_id
                .as_ref()
                .map(|id| {
                    source.call.arguments[id]
                        .input()
                        .expect("weight input")
                        .to_owned()
                })
                .unwrap_or_default(),
            samples: domain.samples.clone(),
            keys: domain.samples.iter().map(|s| s.value).collect(),
            base_key_idx: domain
                .samples
                .iter()
                .position(|s| s.id == domain.base_sample_id)
                .unwrap_or(0),
            base_sample_id: domain.base_sample_id.clone(),
        }
    }
}

impl FunctionPayload for BlendShapeConstraint {
    type Layout = Option<Arc<Self::Source>>;
    type Source = WeightFunction<WeightConstraint>;

    fn into_source(self, previous: Self::Layout) -> Self::Source {
        let call = weight_call(
            previous.as_deref(),
            "constraint",
            self.id,
            self.parameter_id,
        );
        let definition = WeightConstraint {
            input_id: call.arguments.keys().next().cloned(),
            output_id: previous
                .as_ref()
                .map_or_else(|| "factor".into(), |f| f.definition.output_id.clone()),
            samples: self.samples,
        };
        WeightFunction { definition, call }
    }

    fn project(source: &Self::Source) -> Self {
        let domain = &source.definition;
        Self {
            id: source.call.id.clone(),
            parameter_id: domain
                .input_id
                .as_ref()
                .map(|id| {
                    source.call.arguments[id]
                        .input()
                        .expect("weight input")
                        .to_owned()
                })
                .unwrap_or_default(),
            samples: domain.samples.clone(),
            keys: domain.samples.iter().map(|s| s.value).collect(),
            weights: domain.samples.iter().map(|s| s.weight).collect(),
        }
    }
}

impl DocumentState {
    pub fn weight_function(&self, id: &str) -> Option<&WeightFunction<SampleWeights>> {
        self.content.blend_key_tables.get(id)?.source()
    }
    pub fn constraint_function(&self, id: &str) -> Option<&WeightFunction<WeightConstraint>> {
        self.content.blend_constraints.get(id)?.source()
    }
}

impl FunctionPayload for BlendShapeBinding {
    type Layout = Option<Arc<Self::Source>>;
    type Source = ShapeFunction<DeltaGrid>;

    fn into_source(self, previous: Self::Layout) -> Self::Source {
        let mut source = ShapeFunction::new(
            previous.as_deref(),
            "delta",
            self.id,
            DeltaGrid {
                output_id: previous
                    .as_ref()
                    .map_or_else(|| "delta".into(), |f| f.definition.output_id.clone()),
                rows: self.keyforms,
            },
            BTreeMap::new(),
            Target::Delta {
                target_id: self.target_id,
                target_kind: self.target_kind,
            },
        );
        source.call.weights = Some(WeightLinks {
            table: (!self.key_table_id.is_empty()).then_some(self.key_table_id),
            constraints: self.constraint_ids,
            mix: self.constraint_mix,
        });
        source
    }

    fn project(source: &Self::Source) -> Self {
        let Target::Delta {
            target_id,
            target_kind,
        } = &source.application.target
        else {
            unreachable!()
        };
        let links = source.call.weights.as_ref().expect("delta inputs");
        Self {
            id: source.application.id.clone(),
            target_id: target_id.clone(),
            target_kind: *target_kind,
            key_table_id: links.table.clone().unwrap_or_default(),
            constraint_ids: links.constraints.clone(),
            constraint_mix: links.mix,
            keyforms: source.definition.rows.clone(),
        }
    }
}

impl ShapeFunction<DeltaGrid> {
    pub fn export(&self) -> crate::function::Export {
        self.export_port(&self.definition.output_id)
    }
}

impl DocumentState {
    pub fn delta_function(&self, id: &str) -> Option<&ShapeFunction<DeltaGrid>> {
        self.content.blend_bindings.get(id)?.source()
    }
}
