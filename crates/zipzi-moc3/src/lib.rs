pub mod decoder;
pub mod encoder;
pub mod importer;
pub mod inspector;
pub mod layout;
mod safety;
pub mod schema;
pub mod types;

pub use decoder::{decode_moc3, DecodedMoc3, ImportIdMapping, ImportReport, TextureSlotInfo};
pub use encoder::{encode_moc3, encode_moc3_into, encode_moc3_with_version, Moc3ExportVersion};
pub use importer::{
    import_from_bare_moc3, import_from_bare_moc3_file, import_from_model3_file,
    import_from_model3_json, DiagnosticSeverity, ImportDiagnostic, ImportResult,
};
pub use inspector::{
    inspect_moc3, inspect_moc3_safety, CanvasInfo, Moc3InspectionReport, Moc3Version, ModelCounts,
    UnsupportedFeature,
};
pub use types::{Moc3Artifact, TextureSlot};

/// Zipzi's model3 companion field, keyed by exported parameter runtime ID.
pub const CURSOR_PREVIEW_MODEL3_FIELD: &str = "ZipziCursorPreview";

/// Whether optional native consistency checks were compiled into this build.
pub const HAS_CORE_VALIDATION: bool = cfg!(has_purism_core);

/// Inspect native model dependencies without evaluating the model or reading images.
pub fn check_native_model(
    doc: &zipzi_core::state::DocumentState,
) -> Result<(), zipzi_core::Status> {
    use zipzi_core::Status;
    let issues = zipzi_core::cubism::model_blockers(doc);
    if !issues.is_empty() {
        return Err(Status::error(
            "SKELETAL_MODEL_NOT_REPRESENTABLE",
            issues
                .iter()
                .map(|i| format!("MOC3 {}: {}", i.object, i.detail))
                .collect::<Vec<_>>()
                .join("\n"),
        ));
    }
    if let Some(id) = doc
        .mesh_order()
        .iter()
        .find(|id| doc.mesh(id).unwrap().texture_repeat.is_some())
    {
        return Err(Status::error(
            "TEXTURE_SAMPLING_NOT_REPRESENTABLE",
            format!("MOC3 cannot store the texture addressing override on mesh {id}"),
        ));
    }
    Ok(())
}
