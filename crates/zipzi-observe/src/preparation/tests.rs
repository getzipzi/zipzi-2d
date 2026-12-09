use super::*;
use zipzi_core::{Canvas, Vec2};
use zipzi_sdk::{AuthoringSession, ConversionControl};

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn fixture() -> (AuthoringSession, zipzi_project::PreparedImageContent) {
    let pixels: Arc<[u8]> = (0..35)
        .flat_map(|i| [255, (i * 3) as u8, 19, if i % 3 == 0 { 0 } else { 255 }])
        .collect::<Vec<_>>()
        .into();
    let image = zipzi_project::PreparedImageContent::from_rgba(
        7,
        5,
        pixels,
        &zipzi_project::ImageMemoryBudget::default(),
    )
    .unwrap();
    let store = zipzi_project::ResourceStore::default();
    let owned = store.adopt_image(image.clone()).unwrap();
    let state = zipzi_core::state::DocumentState::new(
        id(1),
        Canvas::new(100., 100., Vec2::new(50., 50.), 10.).into(),
    )
    .unwrap();
    let mut session =
        AuthoringSession::new(zipzi_sdk::Snapshot::new(state, Default::default()).unwrap());
    let mut draft = session.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.create_empty_asset(id(2), "texture".into())?;
            edit.replace_image(&id(2), owned)?;
            edit.create_mesh(
                zipzi_sdk::rectangle_mesh(
                    &id(3),
                    "mesh",
                    &id(2),
                    Vec2::new(40., 40.),
                    Vec2::new(60., 60.),
                )
                .unwrap(),
            )
        })
        .unwrap();
    session.publish(draft.prepare("fixture").unwrap()).unwrap();
    (session, image)
}

fn plan(snapshot: &SourcedSnapshot, budget: Option<u64>) -> planning::ObservationTexturePlan {
    match planning::plan_textures(
        planning::texture_sources(snapshot.snapshot.document()).unwrap(),
        budget.map_or_else(Default::default, |max_rgba_bytes| {
            planning::ObservationTexturePolicy::FitBudget { max_rgba_bytes }
        }),
        planning::DEFAULT_OBSERVATION_TEXTURE_RGBA_BYTES,
    )
    .unwrap()
    {
        planning::ObservationTexturePlanning::Ready { plan } => plan,
        _ => panic!("fixture must fit"),
    }
}

fn resolve(
    snapshot: &SourcedSnapshot,
    plan: &planning::ObservationTexturePlan,
    alpha: bool,
) -> ResolvedObservation {
    let input =
        ObservationInput::capture_from_snapshot_with_quality(snapshot, &Default::default(), true)
            .unwrap();
    ResolvedObservation::capture_many_with_plan(
        vec![input],
        plan,
        ObservationCaptureLimits::default(),
        alpha,
        &ConversionControl::default(),
    )
    .unwrap()
    .remove(0)
}

fn view() -> RenderRequest {
    RenderRequest {
        width: 64,
        height: 64,
        roi: ModelRoi {
            x0: 30.,
            y0: 30.,
            x1: 70.,
            y1: 70.,
        },
        padding_model: 0.,
        topology: None,
        quality: true,
        skin_weights: None,
        bones: None,
        diagnostics: None,
    }
}

#[test]
#[ignore = "requires a GPU"]
fn render_export_tiles_match_full_frame_at_boundaries() {
    use zipzi_core::evaluation::{OffscreenFrame, RenderCommand};

    let (session, _) = fixture();
    let snapshot = session.read_snapshot();
    let mut captured = resolve(&snapshot, &plan(&snapshot, None), false);
    let mut request = view();
    request.quality = false;
    let mut observer = Observer::new(ObserverConfig {
        width: 64,
        height: 64,
    })
    .unwrap();
    let viewport =
        crate::gpu::scene_viewport(request.width, request.height, request.mapping().unwrap());
    let render_both = |observer: &mut Observer, captured: &ResolvedObservation| {
        let full = observer.render(captured, request.clone()).unwrap().rgba;
        let tiled = observer
            .render_tiles(
                &captured.input.frame,
                viewport,
                19,
                &ConversionControl::default(),
            )
            .unwrap();
        assert!(full.iter().any(|value| *value > 0));
        assert_eq!(full.len(), tiled.len());
        (full, tiled)
    };
    for repeat in [false, true] {
        let drawable = &mut captured.input.frame.drawables[0];
        if repeat {
            drawable.texture_repeat = Some(true);
            for uv in Arc::make_mut(&mut drawable.uvs) {
                uv.x *= 8.;
                uv.y *= 8.;
            }
        }
        let (full, tiled) = render_both(&mut observer, &captured);
        assert!(full
            .iter()
            .zip(tiled)
            .all(|(full, tiled)| full.abs_diff(tiled) <= 1));
    }
    let (unclipped, _) = render_both(&mut observer, &captured);
    let frame = &mut captured.input.frame;
    let mesh = frame.drawables[0].id.clone();
    let mask_mesh = id(16);
    let mut mask = frame.drawables[0].clone();
    mask.id = mask_mesh.clone();
    mask.visible = false;
    for point in &mut mask.positions {
        point.x = 40. + (point.x - 40.) * 0.4;
    }
    frame.drawables[0].masks.push(mask.id.clone());
    frame.drawables.push(mask);
    frame.render_plan = vec![
        RenderCommand::DrawMesh {
            mesh_id: mask_mesh.clone(),
        },
        RenderCommand::DrawMesh {
            mesh_id: mesh.clone(),
        },
    ];
    let (masked, tiled) = render_both(&mut observer, &captured);
    assert_ne!(unclipped, masked);
    let mask_max_error = masked
        .iter()
        .zip(tiled)
        .map(|(full, tile)| full.abs_diff(tile))
        .max()
        .unwrap();

    let frame = &mut captured.input.frame;
    let group = id(17);
    frame.offscreens.push(OffscreenFrame {
        id: group.clone(),
        owner_part_id: id(18),
        enabled: true,
        opacity: 0.5,
        multiply_color: [1.; 4],
        ..Default::default()
    });
    frame.drawables[0].part_id = id(18);
    frame.render_plan = vec![
        RenderCommand::DrawMesh { mesh_id: mask_mesh },
        RenderCommand::BeginOffscreen {
            offscreen_id: group.clone(),
        },
        RenderCommand::DrawMesh { mesh_id: mesh },
        RenderCommand::EndOffscreen {
            offscreen_id: group,
        },
    ];
    let (grouped, tiled) = render_both(&mut observer, &captured);
    assert_ne!(masked, grouped);
    let group_max_error = grouped
        .iter()
        .zip(tiled)
        .map(|(full, tile)| full.abs_diff(tile))
        .max()
        .unwrap();
    assert!(
        mask_max_error <= 1 && group_max_error <= 1,
        "maximum tiled error: mask {mask_max_error}, Offscreen {group_max_error}"
    );

    request.width = u32::MAX;
    assert_eq!(
        observer
            .check_scene_surface(
                &SceneFrame {
                    snapshot: &snapshot,
                    frame: captured.input.frame.clone(),
                },
                &request
            )
            .unwrap_err()
            .code,
        "TILE_COMPOSITION_UNSUPPORTED",
    );
}

#[test]
fn original_reuses_source_arc_and_a_batch_shares_all_prepared_textures_and_report() {
    let (session, image) = fixture();
    let snapshot = session.read_snapshot();
    let inputs = (0..2)
        .map(|_| {
            ObservationInput::capture_from_snapshot_with_quality(
                &snapshot,
                &Default::default(),
                true,
            )
            .unwrap()
        })
        .collect();
    let captures = ResolvedObservation::capture_many_with_plan(
        inputs,
        &plan(&snapshot, None),
        ObservationCaptureLimits::default(),
        true,
        &ConversionControl::default(),
    )
    .unwrap();
    assert!(Arc::ptr_eq(&captures[0].textures, &captures[1].textures));
    assert!(Arc::ptr_eq(
        &captures[0].texture_report,
        &captures[1].texture_report
    ));
    assert!(Arc::ptr_eq(
        &captures[0].textures[0].data.rgba,
        &image.texture().rgba
    ));
    assert_eq!(captures[0].texture_report().resized_count, 0);
}

#[test]
fn fit_budget_preserves_source_digest_and_alpha_coverage_but_changes_render_digest() {
    let (session, _) = fixture();
    let snapshot = session.read_snapshot();
    let original = resolve(&snapshot, &plan(&snapshot, None), true);
    let fit = resolve(&snapshot, &plan(&snapshot, Some(4)), true);
    assert_eq!(original.scene_digest(), fit.scene_digest());
    assert_eq!(
        serde_json::to_value(
            original
                .quality(&view(), None, &Default::default())
                .unwrap()
        )
        .unwrap(),
        serde_json::to_value(fit.quality(&view(), None, &Default::default()).unwrap()).unwrap()
    );
    assert_ne!(
        original.render_digest(view()).unwrap(),
        fit.render_digest(view()).unwrap()
    );
    let report = fit.texture_report();
    assert_eq!(
        (
            report.source_rgba_bytes,
            report.render_rgba_bytes,
            report.resized_count
        ),
        (140, 4, 1)
    );
    assert_eq!(
        report.textures[0].render_size,
        ObservationTextureSize {
            width: 1,
            height: 1
        }
    );
    assert_eq!(
        report.textures[0].source_content_identity,
        original.texture_report().textures[0].source_content_identity
    );
    assert_ne!(
        report.textures[0].render_rgba_hash,
        original.texture_report().textures[0].render_rgba_hash
    );
    assert_eq!(
        AREA_FILTER_VERSION,
        zipzi_render::texture::STRAIGHT_RGBA_AREA_FILTER_VERSION
    );
}

#[test]
fn equivalent_actual_inputs_have_equal_render_digests_across_policies() {
    let (session, _) = fixture();
    let snapshot = session.read_snapshot();
    let original = resolve(&snapshot, &plan(&snapshot, None), true);
    let fit_original = resolve(&snapshot, &plan(&snapshot, Some(140)), true);
    assert_eq!(
        original.render_digest(view()).unwrap(),
        fit_original.render_digest(view()).unwrap()
    );
    let fit_four = resolve(&snapshot, &plan(&snapshot, Some(4)), true);
    let fit_five = resolve(&snapshot, &plan(&snapshot, Some(5)), true);
    assert_eq!(
        fit_four.render_digest(view()).unwrap(),
        fit_five.render_digest(view()).unwrap()
    );
}

#[test]
fn geometry_quality_does_not_require_or_retain_source_alpha_samples() {
    let (session, _) = fixture();
    let snapshot = session.read_snapshot();
    let capture = resolve(&snapshot, &plan(&snapshot, Some(4)), false);
    assert!(capture.textures[0].source_alpha.is_none());
    let request = RenderRequest {
        quality: false,
        topology: Some(zipzi_sdk::TopologyOverlay {
            strain: true,
            ..Default::default()
        }),
        ..view()
    };
    assert!(!capture
        .quality(&request, None, &Default::default())
        .unwrap()
        .is_empty());
}

#[test]
fn streaming_frames_reuse_one_preparation_and_reject_a_different_source() {
    let (session, _) = fixture();
    let snapshot = session.read_snapshot();
    let control = ConversionControl::default();
    for budget in [None, Some(4)] {
        TEXTURE_PREPARATIONS.with(|count| count.set(0));
        let prepared = PreparedObservationTextures::from_snapshot(
            &snapshot,
            &plan(&snapshot, budget),
            Default::default(),
            false,
            &control,
        )
        .unwrap();
        for _ in 0..2 {
            let input =
                ObservationInput::capture_from_snapshot(&snapshot, &Default::default()).unwrap();
            let capture = prepared.resolve(input, &control).unwrap();
            assert!(Arc::ptr_eq(&capture.textures, &prepared.textures));
            assert!(Arc::ptr_eq(&capture.texture_report, &prepared.report));
            assert!(capture.textures[0].source_alpha.is_none());
        }
        assert_eq!(TEXTURE_PREPARATIONS.with(|count| count.get()), 1);
        let draft = session.begin_draft().read_snapshot().unwrap();
        let input = ObservationInput::capture_from_snapshot(&draft, &Default::default()).unwrap();
        assert_eq!(
            prepared.resolve(input, &control).unwrap_err().code,
            "MIXED_DOCUMENT_SNAPSHOTS"
        );
    }
}

#[cfg(feature = "gpu")]
#[test]
fn render_resolves_topology_targets_once_for_pixels_and_quality() {
    use crate::{topology::SELECTION_RESOLUTIONS, Observer, ObserverConfig};
    use zipzi_sdk::{ObjectTarget, TopologyOverlay};

    let (mut session, _) = fixture();
    let mut draft = session.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.create_mesh(zipzi_sdk::rectangle_mesh(
                &id(4),
                "right mesh",
                &id(2),
                Vec2::new(75., 40.),
                Vec2::new(90., 60.),
            )?)
        })
        .unwrap();
    session
        .publish(draft.prepare("second mesh").unwrap())
        .unwrap();
    let snapshot = session.read_snapshot();
    let capture = resolve(&snapshot, &plan(&snapshot, None), true);
    let mut observer = Observer::new(ObserverConfig {
        width: 100,
        height: 100,
    })
    .unwrap();
    let request = |targets| RenderRequest {
        width: 100,
        height: 100,
        roi: ModelRoi {
            x0: 0.,
            y0: 0.,
            x1: 100.,
            y1: 100.,
        },
        topology: Some(TopologyOverlay {
            targets,
            topology_only: true,
            ..Default::default()
        }),
        ..view()
    };
    let render = |observer: &mut Observer, targets, expected_resolutions| {
        SELECTION_RESOLUTIONS.with(|count| count.set(0));
        let output = observer.render(&capture, request(targets)).unwrap();
        assert_eq!(
            SELECTION_RESOLUTIONS.with(|count| count.get()),
            expected_resolutions
        );
        output
    };
    let some = render(&mut observer, Some(vec![ObjectTarget::Mesh(id(3))]), 1);
    let all = render(&mut observer, None, 0);
    let empty = render(&mut observer, Some(vec![]), 1);
    assert_eq!(some.quality.len(), 1);
    assert_eq!(some.quality[0].mesh_id, id(3));
    assert_eq!(some.quality[0].triangles.len(), 2);
    assert!(some.quality[0].texture_coverage.is_some());
    assert_eq!(all.quality.len(), 2);
    assert!(empty.quality.is_empty());
    assert!(empty.rgba.iter().all(|&byte| byte == 0));
    for (index, (selected, all)) in some
        .rgba
        .chunks_exact(4)
        .zip(all.rgba.chunks_exact(4))
        .enumerate()
    {
        if index % 100 >= 70 {
            assert_eq!(selected, [0; 4]);
        } else {
            assert_eq!(selected, all);
        }
    }
    assert!(all
        .rgba
        .chunks_exact(4)
        .enumerate()
        .any(|(index, rgba)| index % 100 >= 70 && rgba[3] > 0));

    let control = ConversionControl::default();
    control.cancel();
    let error = observer
        .render_controlled(
            &capture,
            request(Some(vec![ObjectTarget::Mesh(id(3))])),
            &control,
        )
        .unwrap_err();
    assert_eq!(error.code, "AUTHORING_CANCELLED");
}

#[test]
fn mismatched_plan_and_workspace_fail_before_source_acquisition() {
    let (session, _) = fixture();
    let snapshot = session.read_snapshot();
    let mut input =
        ObservationInput::capture_from_snapshot(&snapshot, &Default::default()).unwrap();
    input.resources = ResourceView::default(); // Acquisition would fail if attempted.
    let mut wrong = plan(&snapshot, None);
    wrong.textures[0].render_size.width += 1;
    assert_eq!(
        ResolvedObservation::capture_many_with_plan(
            vec![input.clone()],
            &wrong,
            ObservationCaptureLimits::default(),
            false,
            &Default::default()
        )
        .unwrap_err()
        .code,
        "TEXTURE_PLAN_MISMATCH"
    );
    let mut limits = ObservationCaptureLimits::default();
    limits.png.max_workspace_bytes = 1;
    assert_eq!(
        ResolvedObservation::capture_many_with_plan(
            vec![input],
            &plan(&snapshot, None),
            limits,
            false,
            &Default::default()
        )
        .unwrap_err()
        .code,
        "DECODE_WORKSPACE_LIMIT"
    );
}
