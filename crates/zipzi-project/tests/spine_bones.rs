use zipzi_core::{
    state::{DocumentState, OwnedDocument},
    Part,
};
use zipzi_project::{spine::import_setup_bones, ProjectIo, ResourceStore, ResourceView};

const PART: &str = "00000000-0000-4000-8000-000000000002";
fn document() -> DocumentState {
    DocumentState::from_owned(OwnedDocument {
        id: "00000000-0000-4000-8000-000000000001".into(),
        parts: vec![Part {
            id: PART.into(),
            runtime_id: "actor".into(),
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap()
}

#[test]
fn failed_import_and_native_save_preserve_existing_content() {
    let original = document();
    let mut edit = original.builder();
    let valid = r#"{"skeleton":{"spine":"4.3.26"},"bones":[{"name":"root","length":-122.18}]}"#;
    assert!(import_setup_bones(&mut edit, PART.into(), &valid.replace("4.3.26", "4.4.0")).is_err());
    assert!(edit.rig().is_none());
    import_setup_bones(&mut edit, PART.into(), valid).unwrap();
    assert_eq!(
        import_setup_bones(&mut edit, PART.into(), valid)
            .unwrap_err()
            .code,
        "RIG_ALREADY_EXISTS"
    );
    let doc = edit.freeze().unwrap().state;
    assert_eq!(
        doc.bone_record(&doc.bone_order()[0])
            .unwrap()
            .part_id
            .as_str(),
        PART
    );
    assert_eq!(doc.rig().unwrap().bones[0].length, -122.18);

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("original.zipzi");
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    let receipt = io
        .save(&original, &ResourceView::default(), &file, None, || true)
        .unwrap();
    io.save(
        &doc,
        &ResourceView::default(),
        &file,
        Some(&receipt.fingerprint),
        || true,
    )
    .unwrap();
    assert_eq!(io.load(&file, || true).unwrap().document.rig(), doc.rig());
}
