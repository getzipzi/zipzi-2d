pub mod decoder;
pub mod encoder;
pub mod importer;
pub mod inspector;
pub mod layout;
mod safety;
pub mod schema;
pub mod types;

pub use decoder::{decode_moc3, DecodedMoc3, ImportIdMapping, ImportReport, TextureSlotInfo};
pub use encoder::{
    check_native_model, encode_moc3, encode_moc3_into, encode_moc3_with_version, Moc3ExportVersion,
};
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
