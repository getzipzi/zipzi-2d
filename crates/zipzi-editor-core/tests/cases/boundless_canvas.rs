use super::support;
use zipzi_core::DrawableFrameBounds;
use zipzi_core::{ModelSetup, Vec2};
use zipzi_editor_core::*;
use zipzi_sdk::rectangle_mesh;

fn fixture() -> anyhow::Result<(Editor, tempfile::TempDir)> {
    fixture_with_source(None)
}

fn fixture_with_source(
    source_canvas: Option<zipzi_core::Canvas>,
) -> anyhow::Result<(Editor, tempfile::TempDir)> {
    fixture_with_artwork(
        source_canvas,
        [Vec2::new(1000., -600.), Vec2::new(1200., -500.)],
        |_| Ok(()),
    )
}

fn fixture_with_artwork(
    source_canvas: Option<zipzi_core::Canvas>,
    [min, max]: [Vec2; 2],
    add_objects: impl FnOnce(&mut zipzi_sdk::Commands<'_>) -> Result<(), zipzi_core::Status>,
) -> anyhow::Result<(Editor, tempfile::TempDir)> {
    let dir = tempfile::tempdir()?;
    let texture = dir.path().join("texture.png");
    std::fs::write(&texture, include_bytes!("../fixtures/accent.png"))?;
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    // Source coordinates must remain independent of the origin and SDK units.
    let canvas = ModelSetup::from(zipzi_core::Canvas::new(
        100.,
        100.,
        Vec2::new(73., -42.),
        1.,
    ));
    let mut session = crate::support::fixture_session(
        &id(1),
        zipzi_core::ModelSetup {
            source_canvas,
            ..canvas
        },
    )?;
    crate::support::publish_fixture(&mut session, "Artwork", |edit| {
        crate::support::insert_image(
            edit,
            crate::support::image_fixture(&id(2), "Artwork", &texture)?,
        )?;
        crate::support::insert_fixture_mesh(
            edit,
            rectangle_mesh(&id(3), "Offset artwork", &id(2), min, max)?,
        )?;
        add_objects(edit)
    })?;
    let saved = crate::support::save_fixture(&mut session, &dir.path().join("boundless.zipzi"))?;
    let document = Document::open(&saved.path)?;
    assert_eq!(document.source_canvas(), source_canvas);
    Ok((support::editor_from_document(document), dir))
}

fn metrics(scale_factor: f32) -> ViewportMetrics {
    ViewportMetrics {
        width: 800.,
        height: 600.,
        scale_factor,
    }
}

fn assert_fitted(frame: &CanvasFrame) {
    let t = frame.transform;
    let center = t.to_viewport(ModelPoint { x: 1100., y: -550. });
    assert!((center.x - 400.).abs() < 0.001, "{center:?}");
    assert!((center.y - 300.).abs() < 0.001, "{center:?}");
    // Fit the tight geometry even when the document origin is far away.
    let a = t.to_viewport(ModelPoint { x: 1000., y: -600. });
    let b = t.to_viewport(ModelPoint { x: 1200., y: -500. });
    assert!(
        (a.x - 40.).abs() < 0.001 && (b.x - 760.).abs() < 0.001,
        "{a:?} {b:?}"
    );
    assert!(a.y >= 30. && b.y <= 570.);
    assert!((t.scale - 3.6).abs() < 0.0001);
}

#[test]
fn first_preview_fits_offset_content_and_picking_uses_the_same_transform() -> anyhow::Result<()> {
    for scale in [1., 2.] {
        let (mut editor, _dir) = fixture()?;
        editor.set_canvas_metrics(metrics(scale));
        let preview = editor.preview_if_needed()?.unwrap();
        let frame = preview.canvas.unwrap();
        assert_fitted(&frame);
        let bounds = frame
            .geometry
            .source
            .viewport_frame
            .model_bounds(false)
            .unwrap();
        assert!(
            bounds == [1000., -600., 1200., -500.],
            "model bounds must stay tight: {bounds:?}"
        );
        assert!(editor.present_frame(frame.clone()));
        let hits = editor.pick_candidates(
            frame
                .transform
                .to_viewport(ModelPoint { x: 1100., y: -550. }),
            Some(frame.version),
        );
        assert!(!hits.is_empty());
        assert!(editor.preview_if_needed()?.is_none());
        let crosshair = editor.overlay().origin_crosshair.unwrap();
        let origin = frame.transform.to_viewport(ModelPoint::default());
        assert_eq!(crosshair, origin);
    }
    Ok(())
}

#[test]
fn fit_command_before_preview_and_after_manual_navigation_uses_content() -> anyhow::Result<()> {
    let (mut editor, _dir) = fixture()?;
    editor.set_canvas_metrics(metrics(2.));
    // Exercise the actual command route without a preexisting geometry cache.
    editor.dispatch(editor.command(CommandId::FitView))?;
    assert_fitted(&editor.preview()?.canvas.unwrap());
    editor.pan_by(ViewportPoint { x: 900., y: 900. });
    editor.set_zoom_at(0.1, None);
    editor.dispatch(editor.command(CommandId::FitView))?;
    assert_fitted(&editor.preview()?.canvas.unwrap());
    let fitted = editor.view();
    editor.set_canvas_metrics(ViewportMetrics {
        width: 400.,
        ..metrics(2.)
    });
    editor.preview()?;
    assert_eq!(
        editor.view(),
        fitted,
        "Resizing must preserve the fitted view"
    );
    Ok(())
}

#[test]
fn fit_uses_only_visible_mesh_artwork_and_can_reach_one_percent() -> anyhow::Result<()> {
    use zipzi_core::{PreciseVec2, RotationPose, RotationTransform, Transform, TransformData};

    let id = |n| uuid::Uuid::from_u128(n).to_string();
    let [min, max] = [Vec2::new(10000., -12000.), Vec2::new(82000., 8000.)];
    let (mut editor, _dir) = fixture_with_artwork(None, [min, max], |edit| {
        let image =
            zipzi_project::ResourceStore::default().prepare_rgba(1, 1, [255, 0, 0, 0].into())?;
        edit.create_empty_asset(id(4), "Transparent texture".into())?;
        edit.replace_image(&id(4), image)?;
        support::insert_fixture_mesh(
            edit,
            rectangle_mesh(
                &id(5),
                "Distant interaction mesh",
                &id(4),
                Vec2::new(0., 400000.),
                Vec2::new(100., 401000.),
            )?,
        )?;
        support::insert_transform(
            edit,
            Transform {
                id: id(6),
                name: "Distant rotation".into(),
                data: TransformData::Rotation(RotationTransform {
                    pose: RotationPose {
                        origin: PreciseVec2::new(0., 500000.),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
    })?;
    editor.set_canvas_metrics(metrics(2.));
    for frame in [editor.preview()?.canvas.unwrap(), {
        editor.pan_by(ViewportPoint { x: 900., y: 900. });
        editor.dispatch(editor.command(CommandId::FitView))?;
        editor.preview()?.canvas.unwrap()
    }] {
        assert!(frame.geometry.mesh_visible(&id(5)));
        assert!(
            frame
                .geometry
                .controls
                .iter()
                .any(|c| c.points[0].y == 500000.)
        );
        assert_eq!(
            frame.geometry.content_bounds(),
            Some([min.x, min.y, max.x, max.y])
        );
        let t = frame.transform;
        assert_eq!(t.scale, 0.01);
        let upper_left = t.to_viewport(ModelPoint { x: min.x, y: max.y });
        let lower_right = t.to_viewport(ModelPoint { x: max.x, y: min.y });
        assert!(upper_left.x >= 0. && upper_left.y >= 0.);
        assert!(lower_right.x <= 800. && lower_right.y <= 600.);
        assert!((upper_left.x + lower_right.x - 800.).abs() < 0.001);
        assert!((upper_left.y + lower_right.y - 600.).abs() < 0.001);
    }
    Ok(())
}

#[test]
fn fit_ignores_a_distant_mesh_sampling_only_transparent_atlas_texels() -> anyhow::Result<()> {
    let asset = uuid::Uuid::from_u128(2).to_string();
    let (mut editor, _dir) = fixture_with_artwork(
        None,
        [Vec2::new(1000., -600.), Vec2::new(1200., -500.)],
        |edit| {
            let mut pixels = vec![0; 8 * 8 * 4];
            pixels[(6 * 8 + 6) * 4 + 3] = 255;
            let atlas =
                zipzi_project::ResourceStore::default().prepare_rgba(8, 8, pixels.into())?;
            edit.replace_image(&asset, atlas)?;
            let mut mesh = rectangle_mesh(
                &uuid::Uuid::from_u128(5).to_string(),
                "Interaction",
                &asset,
                Vec2::new(0., 50000.),
                Vec2::new(100., 50100.),
            )?;
            // The opaque texel is inside the UV bounding box but outside the triangle.
            mesh.triangles.truncate(1);
            mesh.uvs[..3].copy_from_slice(&[
                Vec2::new(0.2, 0.8),
                Vec2::new(0.85, 0.8),
                Vec2::new(0.2, 0.15),
            ]);
            support::insert_fixture_mesh(edit, mesh)
        },
    )?;
    editor.set_canvas_metrics(metrics(1.));
    assert_fitted(&editor.preview()?.canvas.unwrap());
    editor.pan_by(ViewportPoint { x: 900., y: 900. });
    editor.dispatch(editor.command(CommandId::FitView))?;
    assert_fitted(&editor.preview()?.canvas.unwrap());
    Ok(())
}

#[test]
fn content_fit_preserves_other_viewports_and_pointer_zoom_anchor() -> anyhow::Result<()> {
    let (mut editor, _dir) = fixture()?;
    editor.set_canvas_metrics(metrics(2.));
    let first = editor.preview()?.canvas.unwrap();
    let first_view = editor.view();
    let second = ViewportId::new();
    editor.register_viewport(second);
    editor.set_viewport_metrics(
        second,
        ViewportMetrics {
            width: 300.,
            height: 200.,
            scale_factor: 1.,
        },
    );
    let binding = editor.viewport_binding(second).unwrap();
    editor.fit_viewport(binding)?;
    assert_ne!(editor.viewport_view(binding).unwrap(), first_view);
    assert_eq!(editor.view(), first_view);
    let focus = ViewportPoint { x: 173., y: 271. };
    let source = first.transform.to_model(focus);
    editor.set_zoom_at(first_view.zoom * 1.5, Some(focus));
    let zoomed = editor
        .preview()?
        .canvas
        .unwrap()
        .transform
        .to_viewport(source);
    assert!((zoomed.x - focus.x).abs() < 0.001 && (zoomed.y - focus.y).abs() < 0.001);
    Ok(())
}

#[test]
fn visibility_changes_preserve_navigation_until_explicit_fit() -> anyhow::Result<()> {
    let (mut editor, _dir) = fixture()?;
    editor.set_canvas_metrics(metrics(1.));
    assert_fitted(&editor.preview()?.canvas.unwrap());
    let fitted = editor.view();
    let mesh = ObjectRef::new(ObjectKind::Mesh, uuid::Uuid::from_u128(3).to_string());
    editor.execute(EditorCommand::SetObjectVisible {
        object: mesh.clone(),
        visible: false,
    })?;
    assert_eq!(editor.view(), fitted);
    // Explicit Fit must evaluate the invalidated geometry before the next frame.
    editor.dispatch(editor.command(CommandId::FitView))?;
    editor.preview_if_needed()?.unwrap();
    assert_eq!(editor.view(), ViewState::default());
    editor.execute(EditorCommand::SetObjectVisible {
        object: mesh,
        visible: true,
    })?;
    editor.preview_if_needed()?.unwrap();
    assert_eq!(editor.view(), ViewState::default());
    editor.dispatch(editor.command(CommandId::FitView))?;
    assert_fitted(&editor.preview_if_needed()?.unwrap().canvas.unwrap());
    Ok(())
}

#[test]
fn animation_can_fit_without_a_modeling_preview() -> anyhow::Result<()> {
    let (mut editor, _dir) = fixture()?;
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.resume_function(editor.active_id().unwrap())?;
    editor.set_canvas_metrics(metrics(2.));
    let request = editor.animation_request().unwrap();
    let evaluated = AnimationEvaluator::default().evaluate(&request, |_, _| true)?;
    let binding = editor.primary_viewport_binding().unwrap();
    let (_, transform) = editor
        .animation_viewport_request(binding, evaluated.identity)
        .unwrap();
    let center = transform.to_viewport(ModelPoint { x: 1100., y: -550. });
    assert!((center.x - 400.).abs() < 0.001 && (center.y - 300.).abs() < 0.001);
    let automatic = editor.view();
    editor.pan_by(ViewportPoint { x: 500., y: 500. });
    editor.dispatch(editor.command(CommandId::FitView))?;
    assert_eq!(editor.view(), automatic);
    Ok(())
}

#[test]
fn new_empty_canvas_round_trips_and_fits_to_actual_pixels() -> anyhow::Result<()> {
    let mut editor = support::new_editor()?;
    assert_eq!(
        editor.document().unwrap().model_setup(),
        zipzi_core::ModelSetup::default()
    );
    assert!(editor.document().unwrap().source_canvas().is_none());
    editor.set_canvas_metrics(metrics(2.));
    assert!(editor.preview()?.canvas.is_some());
    editor.pan_by(ViewportPoint { x: 100., y: -100. });
    editor.dispatch(editor.command(CommandId::FitView))?;
    assert_eq!(editor.view(), ViewState::default());
    let output = tempfile::tempdir()?;
    let save = editor.prepare_save(
        editor.active_id().unwrap(),
        &output.path().join("empty"),
        false,
    )?;
    editor.finish_save(&mut save.run())?;
    assert!(!editor.document().unwrap().modified());
    let reopened = Document::open(editor.document().unwrap().path().unwrap())?;
    assert_eq!(reopened.model_setup(), zipzi_core::ModelSetup::default());
    Ok(())
}

#[test]
fn imported_rectangle_does_not_change_fitting_or_picking() -> anyhow::Result<()> {
    let mut views = Vec::new();
    for source in [
        None,
        Some(zipzi_core::Canvas::new(
            8000.,
            16000.,
            Vec2::new(4000., 8000.),
            100.,
        )),
    ] {
        let (mut editor, _dir) = fixture_with_source(source)?;
        assert_eq!(editor.document().unwrap().source_canvas(), source);
        editor.set_canvas_metrics(metrics(2.));
        let frame = editor.preview()?.canvas.unwrap();
        assert_fitted(&frame);
        let view = editor.view();
        views.push(view);
        assert!(editor.present_frame(frame.clone()));
        assert!(
            !editor
                .pick_candidates(
                    frame
                        .transform
                        .to_viewport(ModelPoint { x: 1100., y: -550. }),
                    Some(frame.version)
                )
                .is_empty()
        );
    }
    assert_eq!(views[0], views[1]);
    Ok(())
}
