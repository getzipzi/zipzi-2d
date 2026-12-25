use zipzi_core::ExportSettings;
use zipzi_editor_core::{Document, Editor, ExportCanvas, TransferFormat};
#[test]
fn moc3_entry_matches_reference_and_rejects_missing_or_ambiguous_entry() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let moc = dir.path().join("actual.moc3");
    std::fs::write(&moc, b"not decoded by entry resolution")?;
    assert!(zipzi_project::resolve_model3_entry(&moc).is_err());
    let contents = r#"{"FileReferences":{"Moc":"actual.moc3"}}"#;
    let entry = dir.path().join("different-name.model3.json");
    std::fs::write(&entry, contents)?;
    assert_eq!(zipzi_project::resolve_model3_entry(&moc).unwrap(), entry);
    std::fs::write(dir.path().join("second.model3.json"), contents)?;
    assert!(zipzi_project::resolve_model3_entry(&moc).is_err());
    Ok(())
}
#[test]
fn export_settings_are_project_data_and_continue_keeps_them_without_output() -> anyhow::Result<()> {
    let mut editor = Editor::new()?;
    let id = editor.active_id().unwrap();
    let doc = editor.document().unwrap();
    let revision = doc.model_generation();
    let source = doc.source_canvas();
    let canvas = ExportCanvas {
        manual: true,
        width: 800.,
        height: 600.,
        origin_x: 300.,
        origin_y: 250.,
        settings: ExportSettings {
            pixels_per_unit: 50.,
            ..Default::default()
        },
    };
    let snapshot = editor.prepare_export(id, revision, canvas)?;
    assert_eq!(
        snapshot.document().setup().export.bounds,
        Some([-300., -350., 500., 250.])
    );
    assert_eq!(
        editor.document().unwrap().export_settings(),
        canvas.validated()?
    );
    assert_eq!(editor.document().unwrap().source_canvas(), source);
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("saved.zipzi");
    let mut completion = editor.prepare_save(id, &path, false)?.run();
    editor.finish_save(&mut completion)?;
    let reopened = Document::open(&path)?;
    assert_eq!(reopened.export_settings(), canvas.validated()?);
    // The next import gets its own document, never overwrites the source.
    editor.new_document()?;
    assert!(editor.prepare_export(id, revision, canvas).is_err());
    Ok(())
}
#[test]
fn editor_hosted_export_publishes_through_runtime_and_releases_its_job() -> anyhow::Result<()> {
    let host = zipzi_editor_core::RuntimeHost::from_runtime(zipzi_runtime::Runtime::new(
        zipzi_runtime::RuntimeLimits {
            task_bytes: 272 << 20,
            ..Default::default()
        },
    ));
    let mut editor = Editor::with_runtime(host.clone());
    let id = editor.new_document()?;
    editor.set_editing_context(zipzi_editor_core::EditingContext::Animation)?;
    let motion = editor.create_timeline_motion(id)?;
    let document = editor.document().unwrap();
    let mut clip = document.view().model().motion(&motion).unwrap().clone();
    let name = clip.name.clone();
    clip.events = (0..4096)
        .map(|index| zipzi_core::document::MotionEvent {
            id: uuid::Uuid::new_v4().to_string(),
            time: index as f32 / 4096.,
            value: "pulse".into(),
            extensions: Default::default(),
            skeletal: None,
        })
        .collect::<Vec<_>>()
        .into();
    let client = host.client_id();
    {
        let mut runtime = host.write();
        let version = runtime
            .subscribe(client, document.runtime_session_id())?
            .cursor;
        let draft = runtime.begin_draft(client, version)?;
        let (draft, ()) = runtime.batch(client, draft, |commands| commands.replace_motion(clip))?;
        runtime.publish(client, draft, "Add export events")?;
    }
    editor.sync_runtime()?;
    let document = editor.document().unwrap();
    let dismissed = document
        .capture_export()?
        .prepare_spine(&Default::default())?;
    assert!(dismissed.spine_issues().is_empty());
    // Only the encoded plan survives preview. Its event-building workspace exceeds 8 MiB.
    assert!((1..(2 << 20)).contains(&host.read().task_bytes()));
    drop(dismissed);
    assert_eq!(host.read().task_bytes(), 0);
    let temp = tempfile::tempdir()?;
    let cold = temp.path().join("cold");
    document
        .capture_export()?
        .publish(TransferFormat::Spine, &cold)?;

    // Under contention the cached export only needs enough space for its output.
    let concurrent = host.read().reserve_transfer(12 << 20)?;
    let output = temp.path().join("spine");
    let captured = document
        .capture_export()?
        .prepare_spine(&Default::default())?;
    let receipt = captured.publish(TransferFormat::Spine, &output)?;
    drop(concurrent);
    assert!(receipt.published);
    let encoded = std::fs::read(output.join("skeleton.json"))?;
    assert_eq!(encoded, std::fs::read(cold.join("skeleton.json"))?);
    let skeleton: serde_json::Value = serde_json::from_slice(&encoded)?;
    assert_eq!(
        skeleton["animations"][name]["events"]
            .as_array()
            .unwrap()
            .len(),
        4096
    );
    assert!(host.read().client_jobs(host.client_id())?.is_empty());
    assert_eq!(host.read().task_bytes(), 0);
    Ok(())
}

#[test]
fn invalid_export_canvas_is_rejected_before_settings_change() -> anyhow::Result<()> {
    let mut editor = Editor::new()?;
    let id = editor.active_id().unwrap();
    let revision = editor.document().unwrap().model_generation();
    let before = editor.document().unwrap().export_settings();
    let mut canvas = editor.export_canvas(id)?;
    canvas.manual = true;
    canvas.width = f32::NAN;
    assert!(editor.prepare_export(id, revision, canvas).is_err());
    assert_eq!(editor.document().unwrap().export_settings(), before);
    Ok(())
}
