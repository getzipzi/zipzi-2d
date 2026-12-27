#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Coordinate space of authoring geometry positions, selected by deformation context.
pub enum GeometrySpace {
    /// Root model coordinate space.
    Model,
    /// Parameter/lattice space of the specified Warp transform.
    WarpParameter(
        /// Stable warp-transform ID defining the parameter/lattice position space.
        String,
    ),
    /// Local space of the specified bone after setup or animation constraints.
    BoneLocal(
        /// Stable bone ID defining the local position space.
        String,
    ),
}
