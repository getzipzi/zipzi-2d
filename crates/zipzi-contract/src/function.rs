//! Persistent Function records. Local IDs belong to their definition or instance.
//! These records are independent of sessions, evaluation caches and the SDK wire.
use crate::document::{MotionKey, MotionSegment, MotionTrackTarget};
use crate::model::{
    BindingSample, BlendShapeTargetKind, BoneKeyform, ConstraintSample, DeltaKeyforms, GlueKeyform,
    MeshKeyform, OffscreenKeyform, Parameter, ParameterKind, PartKeyform, RotationKeyform,
    VertexId, WarpKeyform,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod timeline;
pub use timeline::{Timeline, TimelineTarget};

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
    Timeline(Timeline),
    MeshGrid(MeshGrid),
    PartGrid(OrdinaryGrid<PartKeyform>),
    GlueGrid(OrdinaryGrid<GlueKeyform>),
    WarpGrid(OrdinaryGrid<WarpKeyform>),
    RotationGrid(OrdinaryGrid<RotationKeyform>),
    BoneGrid(OrdinaryGrid<BoneKeyform>),
    MappedAppearance(MappedAppearance),
    SampleWeights(SampleWeights),
    WeightConstraint(WeightConstraint),
    Delta(DeltaGrid),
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
    Control(ControlDomain),
    Seconds {
        duration: f32,
        fps: f32,
        restricted_beziers: bool,
    },
}

/// Numerical inputs to selection and evaluation, independent of host metadata.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlDomain {
    pub minimum: f32,
    pub maximum: f32,
    pub default_value: f32,
    pub decimal_places: i32,
    pub repeat: bool,
}

impl From<&Parameter> for ControlDomain {
    fn from(parameter: &Parameter) -> Self {
        Self {
            minimum: parameter.minimum,
            maximum: parameter.maximum,
            default_value: parameter.default_value,
            decimal_places: parameter.decimal_places,
            repeat: parameter.repeat,
        }
    }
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
    pub fn from_parameter(parameter: Parameter) -> (Self, Driver) {
        (
            Self {
                domain: Domain::Control(ControlDomain::from(&parameter)),
                id: parameter.id,
                name: parameter.name,
            },
            Driver::Control {
                runtime_id: parameter.runtime_id,
                classification: parameter.kind,
            },
        )
    }

    /// Project one control for callers that still consume parameter records.
    pub fn parameter(&self, driver: &Driver) -> Option<Parameter> {
        let Domain::Control(ControlDomain {
            minimum,
            maximum,
            default_value,
            decimal_places,
            repeat,
        }) = self.domain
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

/// Connections are local call IDs in the containing composite. The table
/// produces sample weights and each constraint produces one scalar factor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightLinks {
    /// An unassigned domain is allowed only for an empty delta.
    pub table: Option<String>,
    pub constraints: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleWeights {
    pub input_id: Option<String>,
    pub output_id: String,
    pub samples: Vec<BindingSample>,
    pub base_sample_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightConstraint {
    pub input_id: Option<String>,
    pub output_id: String,
    pub samples: Vec<ConstraintSample>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeltaGrid {
    pub output_id: String,
    pub rows: DeltaKeyforms,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub id: String,
    pub function_id: String,
    /// Callee input ID to enclosing input ID. A grid's axes are its formal inputs.
    pub arguments: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights: Option<WeightLinks>,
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
    pub segments: std::sync::Arc<Vec<MotionSegment>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridAxis {
    /// Pending editing axes have no argument and contribute no coordinate.
    #[serde(default)]
    pub unassigned: bool,
    pub id: String,
    pub samples: Vec<BindingSample>,
}

/// The first assigned axis varies fastest. With no assigned axis the target
/// retains its base value and the grid has no keyforms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrdinaryGrid<K> {
    pub output_id: String,
    pub axes: Vec<GridAxis>,
    pub keyforms: Vec<K>,
}

/// Map the owning Part's selection to independent Offscreen appearance rows.
/// A negative entry means neutral appearance. Repeated entries share a row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappedAppearance {
    pub output_id: String,
    pub part_keyform_indices: Vec<i32>,
    pub keyforms: Vec<OffscreenKeyform>,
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
    Timeline {
        channel: TimelineTarget,
    },
    Motion {
        channel: MotionTrackTarget,
    },
    Delta {
        target_id: String,
        target_kind: BlendShapeTargetKind,
    },
    Control {
        instance_id: String,
        input_id: String,
    },
    Warp {
        transform_id: String,
    },
    Rotation {
        transform_id: String,
    },
    Bone {
        bone_id: String,
    },
    Part {
        part_id: String,
    },
    Glue {
        glue_id: String,
    },
    Offscreen {
        offscreen_id: String,
        part_id: String,
    },
    Mesh {
        mesh_id: String,
    },
}
