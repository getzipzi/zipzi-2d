//! One Cartesian layout, with independent ownership of each output buffer.
//! Stable IDs live on axes and ports, never on individual row slots.
use super::{GridAxis, Unit};
use crate::{
    model::{Vec2, VertexId},
    skeleton::MeshVertexOffset,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sampling {
    Ordinary,
    Exact,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleTable {
    pub axes: Arc<Vec<GridAxis>>,
    pub sampling: Sampling,
    pub outputs: BTreeMap<String, Column>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Column {
    Scalar {
        unit: Unit,
        values: Arc<Vec<f32>>,
    },
    Positions {
        vertex_ids: Arc<Vec<VertexId>>,
        values: Arc<Vec<Arc<Vec<Vec2>>>>,
    },
    VertexOffsets {
        values: Arc<Vec<Arc<Vec<MeshVertexOffset>>>>,
    },
    OptionalOrder {
        values: Arc<Vec<Option<f32>>>,
    },
}

impl Column {
    pub fn cells(&self) -> usize {
        match self {
            Self::Scalar { values, .. } => values.len(),
            Self::Positions { values, .. } => values.len(),
            Self::VertexOffsets { values } => values.len(),
            Self::OptionalOrder { values } => values.len(),
        }
    }
}

impl SampleTable {
    /// Derived from the selection shared by the outputs of an ordinary table.
    pub const DOMAIN: &'static str = "$domain";
    pub const OFFSETS: &'static str = "offsets";

    pub fn offsets(&self, port: &str) -> Option<&[Arc<Vec<MeshVertexOffset>>]> {
        match self.outputs.get(port)? {
            Column::VertexOffsets { values } => Some(values),
            _ => None,
        }
    }
    pub fn offsets_mut(&mut self, port: &str) -> Option<&mut [Arc<Vec<MeshVertexOffset>>]> {
        match self.outputs.get_mut(port)? {
            Column::VertexOffsets { values } => Some(Arc::make_mut(values).as_mut_slice()),
            _ => None,
        }
    }
}
