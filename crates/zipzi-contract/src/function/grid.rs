//! Native Function definitions use the same table for every row type.
use super::{GridAxis, ScalarCell, Unit};
use serde::{Deserialize, Serialize};

/// The first assigned axis varies fastest. With no assigned axis there are no rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid<R> {
    pub axes: Vec<GridAxis>,
    pub rows: Vec<R>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrdinaryGrid<R> {
    pub output_id: String,
    pub table: Grid<R>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScalarGrid {
    pub unit: Unit,
    pub table: Grid<ScalarCell>,
}

impl ScalarGrid {
    pub const OUTPUT: &'static str = "value";
}

/// Sparse mesh-local deltas. An empty cell is neutral even on a skinned mesh.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeformCell {
    pub samples: Vec<String>,
    pub offsets: Vec<crate::skeleton::MeshVertexOffset>,
}
