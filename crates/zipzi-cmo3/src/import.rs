//! Native readers for Cubism Editor CAFF object graphs. No source extraction or
//! dependence on an adjacent runtime export is used to reconstruct the rig.
mod animation;
mod archive;
mod form_animation;
mod frame_step;
mod graph;
mod metadata;
mod model;
mod morph;
#[cfg(feature = "test-support")]
pub mod test_support;
mod workspace;
use crate::Cmo3Error;
use std::collections::HashMap;
use zipzi_core::state::DocumentState;
type Result<T> = std::result::Result<T, Cmo3Error>;
fn invalid(message: impl Into<String>) -> Cmo3Error {
    Cmo3Error::InvalidDocument(message.into())
}
pub struct ImportedModel {
    pub document: DocumentState,
    /// PNG bytes keyed by the document's draft source paths.
    pub images: HashMap<String, Vec<u8>>,
    /// Image asset IDs whose active texture input is a packed atlas region.
    /// Project import uses these to recover independent mesh artwork.
    pub atlas_assets: std::collections::HashSet<String>,
}
pub fn import_model(bytes: &[u8]) -> Result<ImportedModel> {
    import_model_with_budget(bytes, usize::MAX)
}
/// Bound archive expansion, XML nodes and resulting document before returning
/// ownership. Hosts reserve `workspace` before calling this function.
pub fn import_model_with_budget(bytes: &[u8], workspace: usize) -> Result<ImportedModel> {
    let resources = archive::read_limited(bytes, workspace / 4)?;
    let xml = std::str::from_utf8(
        resources
            .get("main.xml")
            .ok_or_else(|| invalid("Missing main.xml"))?,
    )
    .map_err(|e| invalid(e.to_string()))?;
    workspace::check_xml(xml.as_bytes(), &resources, workspace, "Cubism")?;
    let parsed = roxmltree::Document::parse(xml).map_err(|e| invalid(e.to_string()))?;
    let graph = graph::Graph::new(&parsed)?;
    let root = parsed
        .root_element()
        .children()
        .find(|n| n.has_tag_name("main"))
        .and_then(|n| n.first_element_child())
        .ok_or_else(|| invalid("Missing Cubism model"))?;
    let model = model::read(
        &graph,
        graph.resolve(root)?,
        &resources,
        (workspace / 8).min(512 << 20),
    )?;
    if model.document.scene_payload_bytes(
        &model
            .document
            .mesh_order()
            .iter()
            .chain(model.document.transform_order())
            .cloned()
            .collect::<Vec<_>>(),
    ) > workspace / 8
    {
        return Err(invalid("Cubism document workspace budget exceeded"));
    }
    Ok(model)
}
pub fn animation_model_paths(bytes: &[u8]) -> Result<Vec<String>> {
    animation::paths(bytes)
}
pub fn import_animation(bytes: &[u8], document: &DocumentState) -> Result<DocumentState> {
    animation::read(bytes, document)
}

/// Bounded CAN3 parsing used after a host has reserved its workspace.
pub fn animation_model_paths_with_budget(bytes: &[u8], workspace: usize) -> Result<Vec<String>> {
    animation::paths_with_budget(bytes, workspace)
}
pub fn import_animation_with_budget(
    bytes: &[u8],
    document: &DocumentState,
    workspace: usize,
) -> Result<DocumentState> {
    animation::read_with_budget(bytes, document, workspace)
}
