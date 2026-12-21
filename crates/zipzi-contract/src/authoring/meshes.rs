crate::api_record! {
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::BinaryWire)]
/// Vertex IDs, authoring-space positions, texture UVs and triangle connectivity for a mesh.
/// Positions and UVs follow vertex_ids order; triangles contain vertex IDs.
/// Positions use model space without a deformation parent, otherwise the parent's
/// local/parameter space.
pub struct MeshGeometry {
    /// Stable vertex IDs in the same order as positions and UVs; IDs need not be contiguous.
    pub vertex_ids: Vec<VertexId>,
    /// Absolute XY coordinates in the mesh authoring space (model space without a deformation
    /// parent, otherwise the parent's local/parameter space), ordered by vertex_ids.
    pub positions: Vec<Vec2>,
    /// Texture UV coordinates ordered by vertex_ids in Zipzi's native Y-down UV convention:
    /// `u = 0` is left, `u = 1` is right, `v = 0` is top, and `v = 1` is bottom.
    pub uvs: Vec<Vec2>,
    /// Triangle entries reference vertex_ids values, never offsets into positions.
    pub triangles: Vec<[VertexId; 3]>,
    /// Optional canonical UV boundary and retained internal structure edges.
    #[serde(default)]
    pub meshing: Option<MeshMeshing>,
}
}

crate::api_record! {
    #[derive(Debug, Clone, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::BinaryWire)]
    /// Specification for creating a mesh. An omitted ID allocates a fresh UUID when
    /// creation executes; an empty texture_asset_id leaves the texture unassigned.
    pub struct MeshCreateSpec {
        /// Human-readable display name; use the stable ID for identity because names can change.
        pub name: String,
        /// Owned vertex IDs, positions, UVs and triangles; triangles contain vertex IDs, not
        /// position offsets.
        pub geometry: MeshGeometry,
        #[serde(default)]
        /// Image-asset ID used by this mesh; the default empty string leaves its texture
        /// reference unassigned.
        pub texture_asset_id: String,
        /// Optional new mesh UUID; None allocates a fresh UUID in the SDK when the create
        /// operation executes.
        pub id: Option<String>,
    }
}

/// Replace a mesh's ordered frames in one edit. Previous indices always refer
/// to the original table, even when the same image occurs more than once.
#[derive(Debug, Clone, Serialize, Deserialize, zipzi_api_derive::ApiShape)]
#[serde(deny_unknown_fields)]
pub struct MeshSequenceEdit {
    /// Empty removes the sequence once all readers have been disconnected.
    pub frames: Vec<MeshSequenceFrame>,
    /// New zero-based setup index. Omit to follow the old frame, or start at zero.
    #[serde(default)]
    pub setup: Option<usize>,
    /// Redirect references to removed frames. Other surviving Hold keys follow their frame.
    #[serde(default)]
    pub redirects: Vec<MeshSequenceRedirect>,
}

/// How to build one frame in the new table.
#[derive(Debug, Clone, Serialize, Deserialize, zipzi_api_derive::ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MeshSequenceFrame {
    /// Keep a frame and its identity. An optional replacement retains its readers.
    Existing {
        index: usize,
        #[serde(default)]
        replacement: Option<crate::skeleton::SequenceFrame>,
    },
    /// Insert an image. Omitted UVs use the mesh's current base UVs.
    Image {
        asset: String,
        #[serde(default)]
        uvs: Option<Vec<Vec2>>,
        #[serde(default)]
        positions: Option<Vec<Vec2>>,
    },
}

/// Explicit destination for Setup and Hold references to one removed frame.
#[derive(Debug, Clone, Serialize, Deserialize, zipzi_api_derive::ApiShape)]
#[serde(deny_unknown_fields)]
pub struct MeshSequenceRedirect {
    pub previous: usize,
    pub destination: usize,
}
