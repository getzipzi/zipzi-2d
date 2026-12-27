//! Transport the complete persistent graph independently of the host's file
//! format. The scene carries static objects, the graph carries sampled values.
//! Projection caches, history, scheduled activations and compiled plans stay out.
use super::*;
use crate::function::*;
use crate::SceneReference;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zipzi_contract::document::ExpressionAsset as ExpressionFields;

mod collect;
pub(crate) use collect::slider_program;
mod edit;
mod library;
pub use library::FunctionReference;
mod restore;
mod sync;
mod wiring;
pub(crate) use wiring::FunctionWiring;
pub(super) use wiring::RootWiring;
pub use wiring::{FunctionCatalog, FunctionTemplate};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionData {
    pub function_graph: FunctionGraph,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub catalog: FunctionCatalog,
    pub character_instance: String,
    pub motion_instances: Vec<String>,
    pub motion_properties: BTreeMap<String, MotionProperties>,
    pub expressions: Vec<Expression>,
    pub glues: Vec<StaticGlue>,
    pub offscreens: Vec<StaticOffscreen>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expression {
    pub fields: ExpressionFields,
    pub source_instance: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionProperties {
    pub name: String,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub track_order: Vec<String>,
    pub track_properties: BTreeMap<String, TrackProperties>,
    pub skeletal_binding: Option<String>,
    pub extensions: BTreeMap<String, Value>,
    pub meta_extensions: MotionMetadata,
    pub opaque_source_ids: Option<BTreeMap<String, String>>,
    pub opaque_source_content_hash: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrackProperties {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub key_aliases: BTreeMap<String, String>,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaticGlue {
    pub id: String,
    pub runtime_id: String,
    pub name: String,
    pub mesh_a_id: SceneReference,
    pub mesh_b_id: SceneReference,
    pub pairs: Vec<GlueVertexPair>,
    pub intensity: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaticOffscreen {
    pub id: String,
    pub runtime_id: String,
    pub name: String,
    pub enabled: bool,
    pub blend_mode: u32,
    pub flags: u8,
    pub masks: Vec<String>,
}
