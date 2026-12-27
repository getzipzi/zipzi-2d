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

/// One absolute lattice. The optional authoring controller follows its
/// geometry row through table edits, but is never interpolated for playback.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    Default,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(deny_unknown_fields)]
pub struct WarpShape {
    pub positions: Vec<Vec2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bezier: Option<crate::warp_bezier::WarpBezier>,
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Column {
    /// Bone-local X or Y. A native round trip must not narrow a translated pivot.
    Coordinate {
        values: Arc<Vec<f64>>,
    },
    /// Ordered selection, never a threshold applied to a continuous curve.
    Reflection {
        values: Arc<Vec<bool>>,
    },
    WarpPoints {
        rows: u32,
        columns: u32,
        values: Arc<Vec<Arc<WarpShape>>>,
    },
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
    pub fn clear(&mut self) {
        match self {
            Self::Coordinate { values } => *values = Arc::default(),
            Self::Reflection { values } => *values = Arc::default(),
            Self::WarpPoints { values, .. } => *values = Arc::default(),
            Self::Scalar { values, .. } => *values = Arc::default(),
            Self::Positions { values, .. } => *values = Arc::default(),
            Self::VertexOffsets { values } => *values = Arc::default(),
            Self::OptionalOrder { values } => *values = Arc::default(),
        }
    }
    pub fn cells(&self) -> usize {
        match self {
            Self::Coordinate { values } => values.len(),
            Self::Reflection { values } => values.len(),
            Self::WarpPoints { values, .. } => values.len(),
            Self::Scalar { values, .. } => values.len(),
            Self::Positions { values, .. } => values.len(),
            Self::VertexOffsets { values } => values.len(),
            Self::OptionalOrder { values } => values.len(),
        }
    }
}

impl SampleTable {
    pub const VALUE: &'static str = "value";

    pub fn scalar_table(axes: Vec<GridAxis>, unit: Unit, values: Vec<f32>) -> Self {
        Self {
            axes: Arc::new(axes),
            sampling: Sampling::Exact,
            outputs: BTreeMap::from([(
                Self::VALUE.into(),
                Column::Scalar {
                    unit,
                    values: Arc::new(values),
                },
            )]),
        }
    }

    pub fn scalar(&self, port: &str) -> Option<(Unit, &[f32])> {
        match self.outputs.get(port)? {
            Column::Scalar { unit, values } => Some((*unit, values)),
            _ => None,
        }
    }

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
