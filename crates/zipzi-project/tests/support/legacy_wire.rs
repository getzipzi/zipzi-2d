//! Historical fixture builder. Only tests that exercise pre-Function wire
//! layouts include this module. Always decode the actual save first, so a
//! broken current document cannot be mistaken for a working migration.
#![allow(dead_code)]
use serde_json::Value;
#[path = "../../src/codec/encode.rs"]
mod encode;
#[path = "../../src/codec/motion_tracks.rs"]
mod motion_tracks;
#[path = "../../src/codec/types.rs"]
mod types;
#[path = "../../src/codec/view.rs"]
mod view;
mod legacy_skeleton {
    // The v48 fixture writer never emits the removed v34 rig field.
    pub type LegacyRig = serde_json::Value;
}
const LAST_LEGACY_DOCUMENT_VERSION: u64 = 48;

pub fn v48(bytes: &[u8]) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.zipzi");
    std::fs::write(&path, bytes).unwrap();
    let opened = zipzi_project::ProjectIo::new(dir.path(), zipzi_project::ResourceStore::default())
        .load(&path, || true)
        .unwrap();
    assert_eq!(
        opened.document_version,
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut wire: Value = serde_json::from_reader(zip.by_name("project.json").unwrap()).unwrap();
    if opened.document_version == zipzi_project::codec::FUNCTION_DOCUMENT_VERSION {
        assert_eq!(
            wire["document"]["function_graph"],
            serde_json::from_slice::<Value>(
                &serde_json::to_vec(&opened.document.function_data().unwrap().function_graph)
                    .unwrap()
            )
            .unwrap()
        );
    }
    let images = serde_json::from_value(wire["document"]["assets"].take()).unwrap();
    serde_json::from_slice(&encode::encode_state(&opened.document, images).unwrap()).unwrap()
}
