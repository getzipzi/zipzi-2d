//! Native Function definitions use the same table for every row type.
use super::GridAxis;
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
