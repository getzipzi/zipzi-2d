//! The queue plays ordered applications. The optional import scene remains a
//! private, separately identified motion and never contributes a second time.
use super::*;
mod curves;
mod links;
use crate::function::{
    Application, Call, Composite, Constant, Export, FunctionDef, FunctionGraph, Instance, Stage,
    StageBinding, Target, Unit,
};
use std::collections::HashMap;
use zipzi_contract::document::ExpressionAsset as Payload;

impl DocumentState {
    /// Resolve the original declarations by import identity, even after
    /// a rename or reuse of an old display name by a different asset.
    pub fn source_expression_ids(&self) -> Option<Vec<String>> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Source {
            file_references: References,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct References {
            expressions: Vec<Entry>,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Entry {
            name: String,
        }

        let source: Source =
            serde_json::from_str(self.model3_settings().source_content.as_deref()?).ok()?;
        let contains = self.identity_lookup();
        let mut ids = HashMap::new();
        Some(
            source
                .file_references
                .expressions
                .into_iter()
                .enumerate()
                .map(|(index, e)| {
                    ids.entry(e.name)
                        .or_insert_with_key(|name| {
                            model3_expression_id(self.id(), index, name, |id| {
                                contains(id) && self.expression(id).is_none()
                            })
                        })
                        .clone()
                })
                .collect(),
        )
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct ExpressionSource {
    pub(crate) binding: StageBinding,
    pub(super) registration: Registration,
    pub(crate) calls: Vec<Arc<Contribution>>,
    pub(crate) links: BTreeMap<String, crate::function::ExpressionCall>,
    pub(super) scene: Option<Arc<FunctionRecord<MotionClipView>>>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Registration {
    pub(super) name: String,
    pub(super) file_type: Option<String>,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    pub(super) extensions: BTreeMap<String, serde_json::Value>,
    pub(super) opaque_source_ids: Option<BTreeMap<String, String>>,
    pub(super) opaque_source_content_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Contribution {
    pub(crate) call: Call,
    pub(super) value: ContributionValue,
    pub(crate) application: Application,
    pub(super) extensions: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum ContributionValue {
    Fixed(Constant),
    Animated(Arc<crate::function::Curve>),
}

impl Contribution {
    fn new(root: &str, entry: ExpressionEntry) -> Self {
        let unit = if entry.blend == Some(ExpressionBlend::Multiply) {
            Unit::Ratio
        } else {
            Unit::Control
        };
        Self {
            call: Call {
                function_id: format!("{root}/value/{}", entry.id),
                id: entry.id.clone(),
                ..Default::default()
            },
            value: ContributionValue::Fixed(Constant {
                unit,
                value: entry.value,
            }),
            application: Application {
                id: entry.id.clone(),
                output_id: entry.id,
                weight: None,
                target: Target::Expression {
                    parameter: entry.target,
                    blend: entry.blend,
                },
            },
            extensions: entry.extensions,
        }
    }
    fn entry(&self) -> ExpressionEntry {
        let Target::Expression { parameter, blend } = &self.application.target else {
            unreachable!()
        };
        ExpressionEntry {
            id: self.application.id.clone(),
            target: parameter.clone(),
            blend: *blend,
            value: match &self.value {
                ContributionValue::Fixed(c) => c.value,
                ContributionValue::Animated(c) => c.initial.value,
            },
            extensions: self.extensions.clone(),
        }
    }
}

impl ExpressionSource {
    pub(super) fn from_payload(
        fields: Payload,
        scene: Option<Arc<FunctionRecord<MotionClipView>>>,
        previous: Option<&Self>,
    ) -> Self {
        let instance_id = format!("expression/{}", fields.id);
        let existing: HashMap<_, _> = previous
            .into_iter()
            .flat_map(|s| &s.calls)
            .map(|c| (c.call.id.as_str(), c))
            .collect();
        let calls = fields
            .entries
            .into_iter()
            .map(|entry| {
                let item = Contribution::new(&instance_id, entry);
                if let Some(old) = existing.get(item.call.id.as_str()) {
                    if old.as_ref() == &item {
                        return Arc::clone(old);
                    }
                }
                Arc::new(item)
            })
            .collect();
        Self {
            binding: StageBinding {
                owner: fields.id,
                phase: Stage::Expression,
                instance_id,
            },
            registration: Registration {
                name: fields.name,
                file_type: fields.file_type,
                fade_in: fields.fade_in,
                fade_out: fields.fade_out,
                extensions: fields.extensions,
                opaque_source_ids: fields.opaque_source_ids,
                opaque_source_content_hash: fields.opaque_source_content_hash,
            },
            calls,
            links: previous.map(|s| s.links.clone()).unwrap_or_default(),
            scene,
        }
    }
    fn payload(&self) -> Payload {
        let r = &self.registration;
        Payload {
            id: self.binding.owner.clone(),
            name: r.name.clone(),
            file_type: r.file_type.clone(),
            fade_in: r.fade_in,
            fade_out: r.fade_out,
            entries: self.entries().collect(),
            extensions: r.extensions.clone(),
            opaque_source_ids: r.opaque_source_ids.clone(),
            opaque_source_content_hash: r.opaque_source_content_hash.clone(),
        }
    }
    pub(crate) fn entries(&self) -> impl Iterator<Item = ExpressionEntry> + '_ {
        self.calls.iter().map(|c| c.entry())
    }
    pub(super) fn append_graph(&self, graph: &mut FunctionGraph) -> Result<(), Status> {
        let id = &self.binding.instance_id;
        let mut body = Composite::default();
        let mut instance = Instance {
            mix_modes: Default::default(),
            function_id: id.clone(),
            drivers: Default::default(),
            applications: Vec::new(),
        };
        self.bind_clock(&mut body, &mut instance);
        for c in &self.calls {
            let key = &c.call.function_id;
            if graph
                .functions
                .insert(
                    key.clone(),
                    match &c.value {
                        ContributionValue::Fixed(v) => FunctionDef::Constant(*v),
                        ContributionValue::Animated(curve) => FunctionDef::Curve((**curve).clone()),
                    },
                )
                .is_some()
            {
                return Err(Status::error("CONFLICTING_FUNCTION", key));
            }
            body.calls.push(c.call.clone());
            body.outputs.push(Export {
                id: c.application.output_id.clone(),
                call_id: c.call.id.clone(),
                output_id: Constant::OUTPUT.into(),
            });
            instance.applications.push(c.application.clone());
        }
        self.append_links(graph, &mut body, &mut instance)?;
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

impl FunctionPayload for ExpressionAsset {
    type Source = ExpressionSource;
    type Layout = Option<Arc<ExpressionSource>>;

    fn into_source(self, previous: Self::Layout) -> ExpressionSource {
        let scene = self.source_scene.map(|value| {
            let previous = previous.as_ref().and_then(|p| p.scene.as_ref());
            if let Some(old) = previous {
                if Arc::ptr_eq(old.view(), &value) {
                    return old.clone();
                }
            }
            let old = previous.and_then(|p| p.source_handle()).cloned();
            // A private scene's track IDs are local to its expression. Only
            // fresh definitions derive a scoped ID. Native IDs survive edits.
            let source = MotionSource::from_clip(Arc::unwrap_or_clone(value), old, Some(&self.id));
            Arc::new(FunctionRecord::Published {
                source: Arc::new(source),
                view: Default::default(),
            })
        });
        ExpressionSource::from_payload(
            Payload {
                id: self.id,
                name: self.name,
                file_type: self.file_type,
                fade_in: self.fade_in,
                fade_out: self.fade_out,
                entries: self.entries,
                extensions: self.extensions,
                opaque_source_ids: self.opaque_source_ids,
                opaque_source_content_hash: self.opaque_source_content_hash,
            },
            scene,
            previous.as_deref(),
        )
    }

    fn project(source: &Self::Source) -> Self {
        Self::from_parts(
            source.payload(),
            source.scene.as_ref().map(|s| s.view().clone()),
        )
    }
}

impl DocumentState {
    pub fn expression_motion_source(&self, id: &str) -> Option<&MotionSource> {
        self.content
            .expressions
            .get(id)?
            .source()?
            .scene
            .as_ref()?
            .source()
    }

    /// Expression fields without the private motion or legacy extension.
    pub fn expression_payload(&self, id: &str) -> Option<Payload> {
        Some(self.expression_function(id)?.payload())
    }

    pub(crate) fn expression_function(&self, id: &str) -> Option<&ExpressionSource> {
        self.content.expressions.get(id)?.source()
    }
    pub fn expression_binding(&self, id: &str) -> Option<&StageBinding> {
        Some(&self.expression_function(id)?.binding)
    }
}
