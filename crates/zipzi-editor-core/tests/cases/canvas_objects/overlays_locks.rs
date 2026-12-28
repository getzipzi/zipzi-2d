use super::super::support::{self, present_canvas as shown};
use super::common::*;
use std::sync::Arc;
use zipzi_editor_core::*;

#[test]
fn bezier_tangent_bends_lattice_persists_and_undo_restores_legacy_shape() -> anyhow::Result<()> {
    let (mut editor, dir, object) = deformer_editor(false)?;
    explicit_warp_grid(&mut editor, &dir, &object)?;
    let original = control_points(&mut editor, &object)?;
    let original_mesh = shown(&mut editor)?.geometry.meshes[0].vertices.clone();
    let overlay = editor.overlay();
    assert_eq!(overlay.vertices.len(), 34);
    let handle = overlay.handles.iter().find(|h| h.round).unwrap().position;
    drag(
        &mut editor,
        handle,
        ViewportPoint {
            x: handle.x,
            y: handle.y - 40.,
        },
        false,
    )?;
    let bent = control_points(&mut editor, &object)?;
    assert_eq!(
        bent.len(),
        25,
        "handle editing must preserve the explicit conversion density"
    );
    for j in [0, 4, 20, 24] {
        assert!(
            (bent[j].x - original[j].x).hypot(bent[j].y - original[j].y) < 0.001,
            "tangent drag must keep anchors fixed"
        );
    }
    assert!(bent[1].y > original[0].y + 1.);
    assert_ne!(
        shown(&mut editor)?.geometry.meshes[0].vertices,
        original_mesh
    );
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    let index_view = editor.document().unwrap().view();
    let stored = index_view.object_details_json(&object).unwrap()["warp"]["bezier"].clone();
    assert!(stored.is_object());
    let id = editor.active_id().unwrap();
    let task = editor.prepare_save(id, &dir.path().join("bezier-saved"), false)?;
    let receipt = editor.finish_save(&mut task.run())?;
    let reopened = Document::open(&receipt.path)?;
    assert_eq!(
        reopened.object_details_json(&object).unwrap()["warp"]["bezier"],
        stored
    );
    let mut reopened = crate::support::editor_from_document(reopened);
    reopened.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 2.,
    });
    reopened.execute(EditorCommand::SelectObject(object.clone()))?;
    assert_eq!(control_points(&mut reopened, &object)?, bent);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(control_points(&mut editor, &object)?, original);
    assert!(
        editor
            .document()
            .unwrap()
            .object_details_json(&object)
            .unwrap()["warp"]
            .get("bezier")
            .is_none()
    );
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(control_points(&mut editor, &object)?, bent);
    assert_eq!(editor.overlay().vertices.len(), 34);
    assert_eq!(
        editor
            .overlay()
            .handles
            .iter()
            .filter(|h| h.round && !h.tangent)
            .count(),
        0 // A single tangent has no transform frame.
    );
    let point = editor
        .overlay()
        .vertices
        .iter()
        .find(|v| v.kind == OverlayVertexKind::WarpGrid && v.id == 6)
        .unwrap()
        .position;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point,
            shift: false,
            alt: false,
        },
    )?;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Move {
            point: ViewportPoint {
                x: point.x + 10.,
                y: point.y,
            },
            left_down: true,
        },
    )?;
    crate::support::pointer_input(&mut editor, CanvasInput::Up { point })?;
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    assert_eq!(
        editor
            .document()
            .unwrap()
            .object_details_json(&object)
            .unwrap()["warp"]["bezier"],
        stored
    );
    Ok(())
}

#[test]
fn fine_point_edits_keep_base_and_keyform_controllers_and_later_delta_retains_detail()
-> anyhow::Result<()> {
    use zipzi_core::WarpBezierEvaluation;
    let shape = |editor: &Editor, object: &ObjectRef| {
        let document = editor.document().unwrap();
        let host = document.runtime_host();
        let captured =
            crate::support::published_snapshot(&host, document.runtime_session_id()).unwrap();
        let model = captured.document();
        let transform = model.transform(&object.id).unwrap();
        if let Some(binding) = model.warp_binding(&object.id) {
            let keyforms = binding.track.properties().unwrap().lattices().unwrap();
            (keyforms[0].positions.clone(), keyforms[0].bezier.clone())
        } else {
            (transform.warp.points.clone(), transform.warp.bezier.clone())
        }
    };
    for bound in [false, true] {
        let (mut editor, dir, object) = if bound {
            let (editor, dir, object, _) = bound_deformer_editor(false, false)?;
            (editor, dir, object)
        } else {
            deformer_editor(false)?
        };
        explicit_warp_grid(&mut editor, &dir, &object)?;
        let handle = editor
            .overlay()
            .handles
            .iter()
            .find(|h| h.round)
            .unwrap()
            .position;
        drag(
            &mut editor,
            handle,
            ViewportPoint {
                x: handle.x,
                y: handle.y - 20.,
            },
            false,
        )?;
        let (before, controller) = shape(&editor, &object);
        let controller = controller.unwrap();
        let history = editor.document().unwrap().history_lengths();
        shown(&mut editor)?;
        assert_eq!(shape(&editor, &object).0, before);
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        let point = editor
            .overlay()
            .vertices
            .iter()
            .find(|v| v.kind == OverlayVertexKind::WarpGrid && v.id == 6)
            .unwrap()
            .position;
        drag(
            &mut editor,
            point,
            ViewportPoint {
                x: point.x + 10.,
                y: point.y - 5.,
            },
            false,
        )?;
        let (detail, stored) = shape(&editor, &object);
        assert_eq!(stored.as_ref(), Some(&controller));
        assert_ne!(detail[6], before[6]);
        for i in 0..detail.len() {
            if i != 6 {
                assert_eq!(detail[i], before[i]);
            }
        }
        assert_eq!(shape(&editor, &object).0, detail);
        shown(&mut editor)?;
        let handle = editor
            .overlay()
            .handles
            .iter()
            .find(|h| h.round)
            .unwrap()
            .position;
        drag(
            &mut editor,
            handle,
            ViewportPoint {
                x: handle.x + 8.,
                y: handle.y - 5.,
            },
            false,
        )?;
        let (after, next) = shape(&editor, &object);
        let expected = next.unwrap().apply_delta(&controller, 4, 4, &detail);
        for (a, b) in after.iter().zip(expected) {
            assert!((a.x - b.x).hypot(a.y - b.y) < 1e-5);
        }
        assert_eq!(after.len(), 25);
        editor.execute(EditorCommand::Undo)?;
        assert_eq!(shape(&editor, &object), (detail.clone(), Some(controller)));
        let was_character = editor.edit_target() == EditTarget::Character;
        if was_character {
            editor.enter_setup(editor.active_id().unwrap())?;
        }
        editor.execute(EditorCommand::SetObjectProperty {
            object: object.clone(),
            field: "warp_authoring.auto_reform".into(),
            value: serde_json::json!(true),
        })?;
        if was_character {
            editor.resume_function(editor.active_id().unwrap())?;
        }
        assert_eq!(shape(&editor, &object).0, detail);
        shown(&mut editor)?;
        let handle = editor
            .overlay()
            .handles
            .iter()
            .find(|h| h.round)
            .unwrap()
            .position;
        drag(
            &mut editor,
            handle,
            ViewportPoint {
                x: handle.x + 8.,
                y: handle.y - 5.,
            },
            false,
        )?;
        let (automatic, controller) = shape(&editor, &object);
        assert_eq!(automatic, controller.unwrap().lattice(4, 4));
        editor.execute(EditorCommand::WarpShape {
            target: editor.warp_transform_target(&object).unwrap(),
            action: zipzi_core::WarpShapeAction::ResetController,
        })?;
        assert_eq!(shape(&editor, &object).0, automatic);
    }
    Ok(())
}

#[test]
fn bezier_keyform_edit_preserves_other_shapes_and_explicit_density() -> anyhow::Result<()> {
    for reversed in [false, true] {
        let (mut editor, dir, object, param) = bound_deformer_editor(false, reversed)?;
        explicit_warp_grid(&mut editor, &dir, &object)?;
        let original = control_points(&mut editor, &object)?;
        let handle = editor
            .overlay()
            .handles
            .iter()
            .find(|h| h.round)
            .unwrap()
            .position;
        let end = ViewportPoint {
            x: handle.x + 24.,
            y: handle.y - 20.,
        };
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Down {
                primary: false,
                point: handle,
                shift: false,
                alt: false,
            },
        )?;
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Move {
                point: end,
                left_down: true,
            },
        )?;
        assert_eq!(control_points(&mut editor, &object)?.len(), 25);
        crate::support::pointer_input(&mut editor, CanvasInput::Cancel)?;
        assert_eq!(control_points(&mut editor, &object)?, original);
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        // Dragging back restores absent controller metadata without changing density.
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Down {
                primary: false,
                point: handle,
                shift: false,
                alt: false,
            },
        )?;
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Move {
                point: end,
                left_down: true,
            },
        )?;
        crate::support::pointer_input(&mut editor, CanvasInput::Up { point: handle })?;
        assert_eq!(control_points(&mut editor, &object)?, original);
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        drag(&mut editor, handle, end, false)?;
        let edited = control_points(&mut editor, &object)?;
        let saved_handle = editor
            .overlay()
            .handles
            .iter()
            .find(|h| h.round)
            .unwrap()
            .position;
        assert!(
            (saved_handle.x - end.x).hypot(saved_handle.y - end.y) < 0.01,
            "handle must follow pointer through parent deformation"
        );
        editor.execute(EditorCommand::SetPreviewParameter {
            parameter_id: param.clone(),
            value: 1.,
        })?;
        let other = control_points(&mut editor, &object)?;
        assert_eq!(other, original);
        editor.execute(EditorCommand::SetPreviewParameter {
            parameter_id: param.clone(),
            value: 0.,
        })?;
        assert_eq!(control_points(&mut editor, &object)?, edited);
        let id = editor.active_id().unwrap();
        let task = editor.prepare_save(id, &dir.path().join("bezier-bound"), false)?;
        let receipt = editor.finish_save(&mut task.run())?;
        let mut reopened = crate::support::editor_from_document(Document::open(&receipt.path)?);
        reopened.set_canvas_metrics(ViewportMetrics {
            width: 512.,
            height: 512.,
            scale_factor: 2.,
        });
        reopened.execute(EditorCommand::SelectObject(object.clone()))?;
        reopened.open_character_axis(reopened.active_id().unwrap(), &param)?;
        reopened.execute(EditorCommand::SetPreviewParameter {
            parameter_id: param,
            value: 0.,
        })?;
        assert_eq!(control_points(&mut reopened, &object)?, edited);
        let handle = reopened
            .overlay()
            .handles
            .iter()
            .find(|h| h.round)
            .unwrap()
            .position;
        assert!((handle.x - saved_handle.x).hypot(handle.y - saved_handle.y) < 0.001);
    }
    Ok(())
}

#[test]
fn overlay_keeps_control_identity_and_reference_deformers_quiet() -> anyhow::Result<()> {
    let (doc, _dir, warp, bone, _) = rich_document()?;
    let mut editor = crate::support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 2.,
    });
    shown(&mut editor)?;
    editor.dispatch(editor.command(CommandId::ToggleDeformers))?;
    let overlay = editor.overlay();
    assert!(
        overlay
            .vertices
            .iter()
            .all(|v| v.kind == OverlayVertexKind::Mesh)
    );
    assert_eq!(overlay.deformers.len(), 1);
    assert!(overlay.deformers.iter().all(|d| !d.selected));
    let id = warp;
    let expected = OverlayVertexKind::Warp;
    editor.execute(EditorCommand::SelectObject(ObjectRef::new(
        ObjectKind::Deformer,
        id,
    )))?;
    let overlay = editor.overlay();
    assert_eq!(overlay.vertices[0].kind, expected);
    assert!(
        overlay.accent_lines.is_empty(),
        "deformers must not inherit mesh styling"
    );
    assert_eq!(overlay.deformers.iter().filter(|d| d.selected).count(), 1);
    let point = overlay.vertices[0].position;
    click(&mut editor, point, false)?;
    assert!(editor.overlay().vertices.iter().any(|v| v.selected));
    editor.execute(EditorCommand::SelectObject(ObjectRef::new(
        ObjectKind::Bone,
        bone,
    )))?;
    let overlay = editor.overlay();
    assert!(overlay.bones[0].selected);
    assert!(overlay.vertices.is_empty());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn glue_overlay_retains_pairs_and_mesh_context_without_editable_vertices() -> anyhow::Result<()> {
    use zipzi_core::{Glue, GlueVertexPair};
    for intensity in [0., 1.] {
        let (mut source, dir) = support::sample_document_with_two_layers()?;
        let receipt = source.save(&dir.path().join("glue-source"))?;
        let id = uuid::Uuid::new_v4().to_string();
        let mut sdk = crate::support::open_fixture(&receipt.path)?;
        let meshes = sdk.snapshot().document().mesh_order().to_vec();
        crate::support::publish_fixture(&mut sdk, "Glue fixture", |edit| {
            crate::support::insert_glue(
                edit,
                Glue {
                    id: id.clone(),
                    runtime_id: id.clone(),
                    name: "Seam".into(),
                    mesh_a_id: (meshes[0].clone()).into(),
                    mesh_b_id: (meshes[1].clone()).into(),
                    intensity,
                    pairs: vec![
                        GlueVertexPair {
                            vertex_a: Some(0),
                            vertex_b: Some(0),
                            weight_a: 0.,
                            weight_b: 1.,
                            ..Default::default()
                        },
                        GlueVertexPair {
                            vertex_a: Some(1),
                            vertex_b: Some(2),
                            weight_a: 0.25,
                            weight_b: 0.75,
                            ..Default::default()
                        },
                    ],
                    binding: None,
                },
            )
        })?;
        crate::support::save_fixture(&mut sdk, &receipt.path)?;
        let mut editor = crate::support::editor_from_document(Document::open(&receipt.path)?);
        editor.set_canvas_metrics(ViewportMetrics {
            width: 512.,
            height: 512.,
            scale_factor: 2.,
        });
        let frame = shown(&mut editor)?;
        editor.execute(EditorCommand::SelectObjects(Vec::new()))?;
        assert!(editor.overlay().glues.is_empty());
        editor.execute(EditorCommand::SetTool(ToolId::Glue))?;
        let overlay = editor.overlay();
        assert_eq!(overlay.glues.len(), 1);
        assert!(!overlay.glues[0].selected);
        assert!(
            overlay.glues[0]
                .points
                .iter()
                .all(|p| p.state == GluePointState::Reference)
        );
        let object = ObjectRef::new(ObjectKind::Glue, &id);
        editor.execute(EditorCommand::SelectObject(object.clone()))?;
        let overlay = editor.overlay();
        assert!(overlay.vertices.is_empty() && overlay.handles.is_empty());
        assert_eq!(
            overlay.reference_lines.len(),
            8,
            "both connected mesh outlines are visible"
        );
        assert!(overlay.glues[0].selected);
        assert!(
            overlay.glues[0]
                .points
                .iter()
                .all(|p| p.state == GluePointState::Reference)
        );
        let pairs = &overlay.glues[0].pairs;
        assert_eq!(pairs.len(), 2);
        assert_eq!(
            pairs[0].0, pairs[0].1,
            "coincident endpoints must not be discarded"
        );
        let (a, b) = pairs[1];
        assert_eq!((a.x - b.x).hypot(a.y - b.y) < 0.01, intensity == 1.);
        let point = pairs[0].0;
        assert_eq!(
            frame.geometry.hit(
                point,
                frame.transform,
                &[object.clone()],
                ToolId::Glue,
                DeformerVisibility::default()
            ),
            Some(HitTarget::Object(object))
        );
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Move {
                point,
                left_down: false,
            },
        )?;
        assert!(editor.overlay().glues[0].hovered);
        assert_eq!(
            editor.overlay().feedback.hovered_object_label.as_deref(),
            Some("Seam")
        );
        click(&mut editor, point, false)?;
        assert!(editor.overlay().vertices.is_empty());
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        editor.execute(EditorCommand::SelectObject(ObjectRef::new(
            ObjectKind::Mesh,
            &meshes[0],
        )))?;
        assert_eq!(
            editor.overlay().glues[0]
                .points
                .iter()
                .map(|p| p.state)
                .collect::<Vec<_>>(),
            vec![
                GluePointState::Editable,
                GluePointState::Reference,
                GluePointState::Editable,
                GluePointState::Reference
            ]
        );
        editor.execute(EditorCommand::ToggleOriginalPoints)?;
        shown(&mut editor)?;
        assert_eq!(
            editor.overlay().glues[0]
                .points
                .iter()
                .map(|p| p.state)
                .collect::<Vec<_>>(),
            vec![
                GluePointState::Editable,
                GluePointState::Reference,
                GluePointState::Editable,
                GluePointState::Reference
            ]
        );
        editor.execute(EditorCommand::ToggleOriginalPoints)?;
        editor.execute(EditorCommand::SelectObject(ObjectRef::new(
            ObjectKind::Mesh,
            &meshes[1],
        )))?;
        editor.execute(EditorCommand::SetTool(ToolId::Select))?;
        let frame = shown(&mut editor)?;
        let points = editor.overlay().glues[0].points.clone();
        assert_eq!(
            points[1].state,
            if intensity == 1. {
                GluePointState::Restricted
            } else {
                GluePointState::Editable
            }
        );
        let point = frame
            .transform
            .to_viewport(frame.geometry.mesh(&meshes[1]).unwrap().vertices[0].1);
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Move {
                point,
                left_down: false,
            },
        )?;
        assert_eq!(editor.canvas_hover_hint().is_some(), intensity == 1.);
        if intensity == 1. {
            assert!(
                editor
                    .overlay()
                    .feedback
                    .point_unavailable
                    .as_deref()
                    .unwrap()
                    .contains("Glue")
            );
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Down {
                    primary: false,
                    point,
                    shift: false,
                    alt: false,
                },
            )?;
            assert!(!crate::support::pointer_input(
                &mut editor,
                CanvasInput::Move {
                    point: ViewportPoint {
                        x: point.x + 10.,
                        y: point.y,
                    },
                    left_down: true,
                },
            )?);
            crate::support::pointer_input(&mut editor, CanvasInput::Cancel)?;
            assert!(editor.overlay().vertices.iter().all(|v| !v.selected));
            assert!(editor.canvas_components().is_empty());
            shown(&mut editor)?;
            // Region selection must keep usable vertices on this mesh while
            // excluding just the disabled Glue endpoints, in both tools.
            for tool in [ToolId::Select, ToolId::Lasso] {
                editor.execute(EditorCommand::SetTool(tool))?;
                let vertices = editor.overlay().vertices.clone();
                assert!(vertices.iter().any(|v| v.editable));
                assert!(vertices.iter().any(|v| !v.editable));
                let min = ViewportPoint {
                    x: vertices
                        .iter()
                        .map(|v| v.position.x)
                        .reduce(f32::min)
                        .unwrap()
                        - 40.,
                    y: vertices
                        .iter()
                        .map(|v| v.position.y)
                        .reduce(f32::min)
                        .unwrap()
                        - 40.,
                };
                let max = ViewportPoint {
                    x: vertices
                        .iter()
                        .map(|v| v.position.x)
                        .reduce(f32::max)
                        .unwrap()
                        + 40.,
                    y: vertices
                        .iter()
                        .map(|v| v.position.y)
                        .reduce(f32::max)
                        .unwrap()
                        + 40.,
                };
                select_area(&mut editor, min, max, false, false)?;
                assert!(
                    editor
                        .overlay()
                        .vertices
                        .iter()
                        .all(|v| v.selected == v.editable)
                );
                click(&mut editor, point, false)?;
                assert!(editor.overlay().vertices.iter().all(|v| !v.selected));
            }
            assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
            editor.execute(EditorCommand::SetTool(ToolId::Select))?;
            editor.execute(EditorCommand::SelectObjects(
                meshes
                    .iter()
                    .map(|id| ObjectRef::new(ObjectKind::Mesh, id))
                    .collect(),
            ))?;
            shown(&mut editor)?;
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Move {
                    point,
                    left_down: false,
                },
            )?;
            assert_eq!(
                editor
                    .overlay()
                    .feedback
                    .active_component
                    .unwrap()
                    .object
                    .id,
                meshes[0],
                "the visible editable handle must hit the controlling selected mesh"
            );
            click(&mut editor, point, false)?;
            assert!(!editor.canvas_components().is_empty());

            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Down {
                    primary: false,
                    point: ViewportPoint {
                        x: point.x - 6.,
                        y: point.y - 6.,
                    },
                    shift: false,
                    alt: false,
                },
            )?;
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Up {
                    point: ViewportPoint {
                        x: point.x + 6.,
                        y: point.y + 6.,
                    },
                },
            )?;
            assert_eq!(
                editor.overlay().glues[0].points[1].state,
                GluePointState::Restricted
            );
            assert!(
                editor
                    .overlay()
                    .vertices
                    .iter()
                    .filter(|v| !v.editable)
                    .all(|v| !v.selected)
            );
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Down {
                    primary: false,
                    point,
                    shift: false,
                    alt: false,
                },
            )?;
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Up {
                    point: ViewportPoint {
                        x: point.x + 8.,
                        y: point.y,
                    },
                },
            )?;
            assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
        }
    }
    Ok(())
}

#[test]
fn mesh_drag_reuses_binding_index_without_mutating_retained_snapshots() -> anyhow::Result<()> {
    let (doc, _dir) = support::sample_document_with_binding(true)?;
    let mut editor = crate::support::editor_from_document(doc);
    editor.open_character_axis(
        editor.active_id().unwrap(),
        &editor.document().unwrap().parameters()[0].id,
    )?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    shown(&mut editor)?;
    let index = editor.document().unwrap().object_index();
    let point = editor.overlay().vertices[0].position;
    let before = shown(&mut editor)?.geometry.meshes[0].vertices.clone();
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point,
            shift: false,
            alt: false,
        },
    )?;
    for distance in [10., 20., 30.] {
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Move {
                point: ViewportPoint {
                    x: point.x + distance,
                    y: point.y,
                },
                left_down: true,
            },
        )?;
        assert!(Arc::ptr_eq(
            &index,
            &editor.document().unwrap().object_index()
        ));
        assert_ne!(shown(&mut editor)?.geometry.meshes[0].vertices, before);
    }
    editor.cancel_gesture();
    assert_eq!(shown(&mut editor)?.geometry.meshes[0].vertices, before);
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn deformer_drag_refreshes_live_properties_and_preserves_old_index_snapshots() -> anyhow::Result<()>
{
    for is_bone in [false, true] {
        let (mut editor, _dir, object) = deformer_editor(is_bone)?;
        let original_view = editor.document().unwrap().view();
        let original = original_view.object_index();
        let original_properties = original_view.object_details_json(&object).unwrap().clone();
        let start = if is_bone {
            editor.overlay().bones[0].origin
        } else {
            editor.overlay().vertices[0].position
        };
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Down {
                primary: false,
                point: start,
                shift: false,
                alt: false,
            },
        )?;
        let mut previous = editor.document().unwrap().view();
        for distance in [10., 20.] {
            let retained_properties = previous.object_details_json(&object).unwrap();
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Move {
                    point: ViewportPoint {
                        x: start.x + distance,
                        y: start.y,
                    },
                    left_down: true,
                },
            )?;
            if is_bone {
                let candidate = editor
                    .canvas_pose_properties(&object)
                    .expect("joint preview")?;
                assert_ne!(candidate[&property::bone::X.key].number().unwrap(), 128.);
            }
            let current_view = editor.document().unwrap().view();
            let current = current_view.object_index();
            assert_ne!(
                current_view.object_details_json(&object).unwrap(),
                retained_properties
            );
            assert_eq!(
                previous.object_details_json(&object).unwrap(),
                retained_properties
            );
            assert_eq!(
                original_view.object_details_json(&object).unwrap(),
                original_properties
            );
            assert_eq!(current.objects.len(), original.objects.len());
            assert_eq!(current.relations().count(), original.relations().count());
            shown(&mut editor)?;
            previous = current_view;
        }
        editor.cancel_gesture();
        assert_eq!(
            editor
                .document()
                .unwrap()
                .object_details_json(&object)
                .unwrap(),
            original_properties
        );
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    }
    Ok(())
}

#[test]
fn locked_deformer_has_gray_controls_and_blocks_control_adjustments() -> anyhow::Result<()> {
    let (doc, _dir, warp, _, _) = rich_document()?;
    let mut editor = crate::support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    let frame = shown(&mut editor)?;
    let object = ObjectRef::new(ObjectKind::Deformer, warp);
    editor.execute(EditorCommand::SelectObject(object.clone()))?;
    let point = editor.overlay().vertices[0].position;
    editor.execute(EditorCommand::SetObjectsLocked {
        objects: vec![object.clone()],
        locked: true,
    })?;
    let overlay = editor.overlay();
    assert!(!overlay.vertices.is_empty() && overlay.vertices.iter().all(|v| !v.editable));
    assert!(!overlay.handles.is_empty() && overlay.handles.iter().all(|h| !h.editable));
    assert!(
        overlay
            .deformers
            .iter()
            .any(|d| d.selected && !d.lines.is_empty())
    );
    assert!(
        editor
            .pick_candidates(point, Some(frame.version))
            .iter()
            .all(|p| p.object != object)
    );
    assert!(
        editor
            .execute(EditorCommand::AdjustDeformer {
                object,
                adjustment: DeformerAdjustment {
                    translation: zipzi_editor_core::ModelVector { x: 1., y: 0. },
                    angle: 0.,
                    scale: 1.
                }
            })
            .is_err()
    );
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    Ok(())
}

#[test]
fn locked_mask_still_clips_unlocked_objects_in_canvas_candidates() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_two_layers()?;
    let mut source = pixel_scene(&mut doc)?;
    let bottom = source.viewport_frame.drawables[0].id.clone();
    let top = source.viewport_frame.drawables[1].id.clone();
    let f = Arc::make_mut(&mut source.viewport_frame);
    f.drawables[0].texture_asset_id = "cutout".into();
    f.drawables[1].masks = vec![bottom.clone()];
    let scene = CanvasScene::new(&doc, source);
    doc.set_objects_locked(&[ObjectRef::new(ObjectKind::Mesh, bottom)], true)?;
    let t = ViewportTransform::new(
        ViewportMetrics {
            width: 512.,
            height: 512.,
            scale_factor: 1.,
        },
        ViewState::default(),
    )
    .unwrap();
    let candidates = |x| {
        scene.candidates_with_locks(
            t.to_viewport(ModelPoint { x, y: 128. }),
            t,
            &[],
            ToolId::Select,
            DeformerVisibility::default(),
            &doc.object_state_index(),
        )
    };
    assert!(candidates(70.).is_empty());
    assert_eq!(
        candidates(190.)
            .iter()
            .map(|p| p.object.id.clone())
            .collect::<Vec<_>>(),
        vec![top]
    );
    Ok(())
}
