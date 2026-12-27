use zipzi_editor_core::*;

#[test]
fn imported_project_bones_are_visible_and_pickable() -> anyhow::Result<()> {
    let Some(path) = std::env::var_os("ZIPZI_BONE_PROJECT") else {
        eprintln!("SKIP: set ZIPZI_BONE_PROJECT to inspect a local project");
        return Ok(());
    };
    let document = Document::open(std::path::Path::new(&path))?;
    assert!(!document.modified());
    let mut editor = super::support::editor_from_document(document);
    editor.reset_view();
    editor.set_canvas_metrics(ViewportMetrics {
        width: 1200.,
        height: 900.,
        scale_factor: 2.,
    });
    editor.set_zoom_at(0.1, None);
    let frame = super::support::present_canvas(&mut editor)?;
    let overlay = editor.overlay();
    let model = editor.document().unwrap().skeletal_document();
    let visible: Vec<_> = frame
        .geometry
        .source
        .viewport_frame
        .bones
        .iter()
        .filter(|b| b.enabled)
        .collect();
    assert!(!overlay.bones.is_empty());
    let mut checked = 0;
    for bone in visible {
        let Some(setup) = model.bone(&bone.id) else {
            panic!("unknown bone {}", bone.id)
        };
        let origin = frame.transform.to_viewport(ModelPoint {
            x: bone.origin[0] as f32,
            y: bone.origin[1] as f32,
        });
        let Some(display) = overlay
            .bones
            .iter()
            .find(|b| (b.origin.x - origin.x).hypot(b.origin.y - origin.y) < 0.01)
        else {
            continue;
        };
        assert!(display.tip.x.is_finite() && display.tip.y.is_finite());
        if setup.length == 0. {
            assert_eq!(display.origin, display.tip);
            assert!(
                editor
                    .pick_candidates(origin, Some(frame.version))
                    .iter()
                    .any(|c| c.object.kind == ObjectKind::Bone && c.object.id == bone.id),
                "missing {}",
                bone.id
            );
            checked += 1;
        }
    }
    assert!(checked > 0);
    Ok(())
}
