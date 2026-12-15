//! Persistent Function records. Local IDs belong to their definition or instance.
//! These records are independent of sessions, evaluation caches and the SDK wire.
use crate::document::{MotionKey, MotionSegment};
use crate::model::{BindingSample, MeshKeyform, Parameter, ParameterKind, VertexId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Definition and instance IDs are independent, stable keys in the document.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionGraph {
    pub functions: BTreeMap<String, FunctionDef>,
    pub instances: BTreeMap<String, Instance>,
}

/// A leaf owns its samples. A composite owns the input declarations and calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FunctionDef {
    Composite(Composite),
    Curve(Curve),
    MeshGrid(MeshGrid),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composite {
    /// Declaration order also determines the default control order.
    pub inputs: Vec<Input>,
    pub calls: Vec<Call>,
    pub outputs: Vec<Export>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub id: String,
    pub name: String,
    pub domain: Domain,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Domain {
    Control {
        minimum: f32,
        maximum: f32,
        default_value: f32,
        decimal_places: i32,
        repeat: bool,
    },
    Seconds {
        duration: f32,
        fps: f32,
        restricted_beziers: bool,
    },
}

/// How the host provides an instance input. Current values are transient.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Driver {
    Control {
        runtime_id: String,
        classification: ParameterKind,
    },
    Clock {
        looping: bool,
    },
}

impl Input {
    /// Split the old public parameter record at the definition/instance boundary.
    pub fn from_parameter(parameter: &Parameter) -> (Self, Driver) {
        (
            Self {
                id: parameter.id.clone(),
                name: parameter.name.clone(),
                domain: Domain::Control {
                    minimum: parameter.minimum,
                    maximum: parameter.maximum,
                    default_value: parameter.default_value,
                    decimal_places: parameter.decimal_places,
                    repeat: parameter.repeat,
                },
            },
            Driver::Control {
                runtime_id: parameter.runtime_id.clone(),
                classification: parameter.kind,
            },
        )
    }

    /// Project one control for callers that still consume parameter records.
    pub fn parameter(&self, driver: &Driver) -> Option<Parameter> {
        let Domain::Control {
            minimum,
            maximum,
            default_value,
            decimal_places,
            repeat,
        } = self.domain
        else {
            return None;
        };
        let Driver::Control {
            runtime_id,
            classification,
        } = driver
        else {
            return None;
        };
        Some(Parameter {
            id: self.id.clone(),
            runtime_id: runtime_id.clone(),
            name: self.name.clone(),
            minimum,
            maximum,
            default_value,
            decimal_places,
            repeat,
            kind: *classification,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub id: String,
    pub function_id: String,
    /// Callee input ID to enclosing input ID. A grid's axes are its formal inputs.
    pub arguments: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub id: String,
    pub call_id: String,
    pub output_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub input_id: String,
    pub output_id: String,
    pub initial: MotionKey,
    pub segments: Vec<MotionSegment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridAxis {
    pub id: String,
    pub samples: Vec<BindingSample>,
}

/// Absolute mesh-local shapes. The first axis varies fastest. Vertex identities
/// include their order so a same-sized, incompatible mesh cannot consume a row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshGrid {
    pub output_id: String,
    pub axes: Vec<GridAxis>,
    pub vertex_ids: Vec<VertexId>,
    /// Numeric key coordinates are derived from the axes, never persisted here.
    pub keyforms: Vec<MeshKeyform>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub function_id: String,
    pub drivers: BTreeMap<String, Driver>,
    /// In execution order, independently of any UI ordering.
    pub applications: Vec<Application>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Application {
    pub id: String,
    pub output_id: String,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Control {
        instance_id: String,
        input_id: String,
    },
    Mesh {
        mesh_id: String,
    },
}
