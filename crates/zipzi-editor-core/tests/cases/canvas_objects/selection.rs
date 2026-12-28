use super::super::support::{self, present_canvas as shown};
use super::common::*;
use std::sync::Arc;
use zipzi_core::{
    Vec2,
    evaluation::{OffscreenFrame, RenderCommand},
};
use zipzi_editor_core::*;

#[test]
fn select_and_lasso_keep_the_selected_vertex_through_move_history() -> anyhow::Result<()> {
    for tool in [ToolId::Select, ToolId::Lasso] {
        let (mut editor, _dir) = setup()?;
        editor.execute(EditorCommand::SetTool(tool))?;
        shown(&mut editor)?;
        let vertex = editor.overlay().vertices[0].clone();
        let start = vertex.position;
        if tool == ToolId::Lasso {
            select_area(
                &mut editor,
                ViewportPoint {
                    x: start.x - 12.,
                    y: start.y - 12.,
                },
                ViewportPoint {
                    x: start.x + 12.,
                    y: start.y + 12.,
                },
                false,
                false,
            )?;
        } else {
            click(&mut editor, start, false)?;
        }
        let selected = |editor: &Editor| {
            editor
                .overlay()
                .vertices
                .clone()
                .into_iter()
                .filter(|v| v.selected)
                .map(|v| v.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(selected(&editor), vec![vertex.id]);
        let before = editor.document().unwrap().selected_vertex_positions();
        drag(
            &mut editor,
            start,
            ViewportPoint {
                x: start.x + 20.,
                y: start.y,
            },
            false,
        )?;
        let after = editor.document().unwrap().selected_vertex_positions();
        assert_ne!(before, after);
        for (command, expected) in [(EditorCommand::Undo, before), (EditorCommand::Redo, after)] {
            editor.execute(command)?;
            shown(&mut editor)?;
            assert_eq!(
                editor.document().unwrap().selected_vertex_positions(),
                expected
            );
            assert_eq!(selected(&editor), vec![vertex.id], "{tool:?}");
        }
    }
    Ok(())
}

#[test]
fn mesh_regeneration_history_discards_selection_of_reused_vertex_ids() -> anyhow::Result<()> {
    let (document, _dir) = support::rectangle_document(false)?;
    let mut editor = support::editor_from_document(document);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    let object = ObjectRef::new(ObjectKind::Mesh, &editor.layers()[0].id);
    editor.execute(EditorCommand::SelectObject(object.clone()))?;
    editor.execute(EditorCommand::GenerateMeshGrid {
        object,
        options: MeshGridOptions {
            columns: 2,
            rows: 2,
        },
        expected_revision: editor.document().unwrap().mesh_generation_revision(),
    })?;
    for (command, vertex_count) in [(EditorCommand::Undo, 4), (EditorCommand::Redo, 9)] {
        shown(&mut editor)?;
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        assert!(editor.overlay().vertices.iter().any(|v| v.selected));
        editor.execute(command)?;
        shown(&mut editor)?;
        let vertices = editor.overlay().vertices.clone();
        assert_eq!(vertices.len(), vertex_count);
        assert!(vertices.iter().all(|v| !v.selected));
    }
    Ok(())
}

#[test]
fn select_all_selects_editable_components_without_history_or_evaluation() -> anyhow::Result<()> {
    for tool in [ToolId::Select, ToolId::Lasso] {
        let (document, _dir) = support::sample_document_with_binding(true)?;
        let parameter = document.parameters()[0].id.clone();
        let mut editor = crate::support::editor_from_document(document);
        editor.open_character_axis(
            editor.active_id().unwrap(),
            &editor.document().unwrap().parameters()[0].id,
        )?;
        editor.set_canvas_metrics(ViewportMetrics {
            width: 512.,
            height: 512.,
            scale_factor: 1.,
        });
        editor.execute(EditorCommand::SetTool(tool))?;
        shown(&mut editor)?;
        let objects = editor.document().unwrap().context().selections.clone();
        let evaluations = editor.evaluation_count();
        for _ in 0..2 {
            editor.dispatch(editor.command(CommandId::SelectAll))?;
            let vertices = editor.overlay().vertices.clone();
            assert_eq!(vertices.len(), 4);
            assert!(vertices.iter().all(|v| v.selected && v.editable));
        }
        assert_eq!(editor.document().unwrap().context().selections, objects);
        assert_eq!(editor.evaluation_count(), evaluations);
        editor.execute(EditorCommand::SetPreviewParameter {
            parameter_id: parameter,
            value: 0.5,
        })?;
        shown(&mut editor)?;
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        assert!(
            editor
                .overlay()
                .vertices
                .iter()
                .all(|v| v.selected && v.editable)
        );
        assert!(
            !editor
                .document()
                .unwrap()
                .parameter_timeline()
                .unwrap()
                .has_keyform(0)
        );
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        assert!(!editor.gesture_active());
        assert!(!editor.document().unwrap().has_pending_edit());
    }
    Ok(())
}

#[test]
fn select_all_objects_respects_visibility_locks_and_viewport_isolation() -> anyhow::Result<()> {
    for mode in 0..4 {
        let (mut editor, _dir) = setup()?;
        let objects: Vec<_> = editor
            .layers()
            .iter()
            .map(|l| ObjectRef::new(ObjectKind::Mesh, &l.id))
            .collect();
        match mode {
            1 => editor.execute(EditorCommand::SetObjectVisible {
                object: objects[1].clone(),
                visible: false,
            })?,
            2 => editor.execute(EditorCommand::SetObjectsLocked {
                objects: vec![objects[1].clone()],
                locked: true,
            })?,
            3 => {
                editor.execute(EditorCommand::SelectObject(objects[0].clone()))?;
                editor.dispatch(editor.command(CommandId::ToggleViewportIsolation))?;
            }
            _ => {}
        }
        editor.execute(EditorCommand::SelectObjects(Vec::new()))?;
        shown(&mut editor)?;
        let history = editor.document().unwrap().history_lengths();
        let evaluations = editor.evaluation_count();
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        let selected = &editor.document().unwrap().context().selections;
        assert_eq!(selected.len(), if mode == 0 { 2 } else { 1 });
        assert!(selected.contains(&objects[0]));
        let expected = selected.clone();
        assert!(editor.canvas_components().is_empty());
        assert!(editor.overlay().vertices.iter().all(|v| !v.selected));
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        assert_eq!(editor.document().unwrap().context().selections, expected);
        assert_eq!(editor.canvas_components().len(), 4 * expected.len());
        assert_eq!(editor.overlay().vertices.len(), 4 * expected.len());
        assert!(
            editor
                .overlay()
                .vertices
                .iter()
                .all(|v| v.selected && v.editable)
        );
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        assert_eq!(editor.evaluation_count(), evaluations);
    }
    Ok(())
}

#[test]
fn select_all_warp_controls_share_one_surface_and_rejects_stale_targets() -> anyhow::Result<()> {
    let (mut editor, _dir, _object, _) = bound_deformer_editor(false, false)?;
    select_first_control(&mut editor)?;
    shown(&mut editor)?;
    editor.dispatch(editor.command(CommandId::SelectAll))?;
    let vertices = editor.overlay().vertices.clone();
    assert!(!vertices.is_empty());
    assert!(vertices.iter().all(|v| v.selected && v.editable));
    let command = editor.command(CommandId::SelectAll);
    editor.pan_by(ViewportPoint { x: 5., y: 0. });
    assert!(!editor.command_available(command));
    assert!(editor.dispatch(command).is_err());
    shown(&mut editor)?;
    assert!(editor.command_available(command));
    editor.new_document()?;
    assert!(!editor.command_available(command));
    assert!(editor.dispatch(command).is_err());

    Ok(())
}

#[test]
fn selection_tools_share_region_modifiers_and_option_click_subtraction() -> anyhow::Result<()> {
    for tool in [ToolId::Select, ToolId::Lasso] {
        let (mut editor, _dir) = setup()?;
        shown(&mut editor)?;
        editor.execute(EditorCommand::SetTool(tool))?;
        let vertices = editor.overlay().vertices.clone();
        let objects = editor.document().unwrap().context().selections.clone();
        let positions = editor.document().unwrap().selected_vertex_positions();
        let evaluations = editor.evaluation_count();
        let area = |editor: &mut Editor, i: usize, shift, alt| {
            let p = vertices[i].position;
            select_area(
                editor,
                ViewportPoint {
                    x: p.x - 22.,
                    y: p.y - 22.,
                },
                ViewportPoint {
                    x: p.x + 22.,
                    y: p.y + 22.,
                },
                shift,
                alt,
            )
        };
        let selected = |editor: &Editor| {
            editor
                .overlay()
                .vertices
                .clone()
                .into_iter()
                .filter(|v| v.selected)
                .map(|v| v.id)
                .collect::<Vec<_>>()
        };
        area(&mut editor, 0, false, false)?;
        assert_eq!(selected(&editor), vec![vertices[0].id]);
        area(&mut editor, 1, true, false)?;
        assert_eq!(selected(&editor).len(), 2);
        // Option wins over Shift, and repeated removal cannot select or start an edit.
        for _ in 0..2 {
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Down {
                    primary: false,
                    point: vertices[0].position,
                    shift: true,
                    alt: true,
                },
            )?;
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Up {
                    point: vertices[0].position,
                },
            )?;
            assert_eq!(selected(&editor), vec![vertices[1].id]);
        }
        area(&mut editor, 0, true, false)?;
        for _ in 0..2 {
            area(&mut editor, 0, true, true)?;
            assert_eq!(selected(&editor), vec![vertices[1].id]);
        }
        area(&mut editor, 1, false, true)?;
        assert!(selected(&editor).is_empty());
        assert_eq!(editor.document().unwrap().context().selections, objects);
        assert_eq!(
            editor.document().unwrap().selected_vertex_positions(),
            positions
        );
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        assert_eq!(editor.evaluation_count(), evaluations);
    }
    Ok(())
}

#[test]
fn selection_tools_share_object_click_and_option_subtraction() -> anyhow::Result<()> {
    for tool in [ToolId::Select, ToolId::Lasso] {
        let (mut editor, _dir) = setup()?;
        editor.execute(EditorCommand::SetTool(tool))?;
        editor.execute(EditorCommand::SelectObjects(Vec::new()))?;
        let point = ViewportPoint { x: 256., y: 256. };
        click(&mut editor, point, false)?;
        assert_eq!(editor.document().unwrap().context().selections.len(), 1);
        for _ in 0..2 {
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Down {
                    primary: false,
                    point,
                    shift: true,
                    alt: true,
                },
            )?;
            crate::support::pointer_input(&mut editor, CanvasInput::Up { point })?;
            assert!(editor.document().unwrap().context().selections.is_empty());
        }
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    }
    Ok(())
}

#[test]
fn object_click_selects_top_surface_without_editing_and_clears_on_empty() -> anyhow::Result<()> {
    let (mut editor, _) = setup()?;
    editor.execute(EditorCommand::SelectObjects(Vec::new()))?;
    let before = editor.evaluation_count();
    let top = editor
        .layers()
        .into_iter()
        .find(|l| l.name == "Second")
        .unwrap()
        .id;
    assert_eq!(editor.active_tool(), ToolId::Select);
    let point = ViewportPoint { x: 256., y: 256. };
    let selection = editor.document().unwrap().context().selections.clone();
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point,
            shift: false,
            alt: false,
        },
    )?;
    assert_eq!(editor.document().unwrap().context().selections, selection);
    assert!(editor.overlay().marquee.is_none());
    // A small release displacement is still a click.
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Up {
            point: ViewportPoint { x: 258., y: 256. },
        },
    )?;
    assert_eq!(editor.document().unwrap().selected_id(), Some(top.as_str()));
    assert!(editor.canvas_components().is_empty());
    assert_eq!(editor.overlay().vertices.len(), 4);
    assert!(editor.overlay().vertices.iter().all(|v| !v.selected));
    assert!(!editor.overlay().handles.is_empty());
    assert_eq!(
        editor
            .document()
            .unwrap()
            .context()
            .inspected
            .as_ref()
            .unwrap()
            .id,
        top
    );
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    assert!(!editor.document().unwrap().has_pending_edit());
    assert!(editor.preview_if_needed()?.is_none());
    assert_eq!(editor.evaluation_count(), before);
    click(&mut editor, ViewportPoint { x: 2., y: 2. }, false)?;
    assert!(editor.document().unwrap().context().selections.is_empty());
    Ok(())
}

#[test]
fn surface_press_cancellation_preserves_selection_and_components() -> anyhow::Result<()> {
    for lost_button in [false, true] {
        let (mut editor, _dir) = setup()?;
        let vertex = editor.overlay().vertices[0].position;
        click(&mut editor, vertex, false)?;
        let selection = editor.document().unwrap().context().selections.clone();
        let components = editor.document().unwrap().selected_vertex_positions();
        assert!(!components.is_empty());
        let point = ViewportPoint { x: 256., y: 256. };
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Down {
                primary: false,
                point,
                shift: false,
                alt: false,
            },
        )?;
        if lost_button {
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Move {
                    point,
                    left_down: false,
                },
            )?;
        } else {
            crate::support::pointer_input(&mut editor, CanvasInput::Cancel)?;
        }
        crate::support::pointer_input(&mut editor, CanvasInput::Up { point })?;
        assert_eq!(editor.document().unwrap().context().selections, selection);
        assert_eq!(
            editor.document().unwrap().selected_vertex_positions(),
            components
        );
        assert!(!editor.gesture_active());
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    }
    Ok(())
}

#[test]
fn object_marquee_can_start_on_an_unselected_surface() -> anyhow::Result<()> {
    for move_event in [false, true] {
        let (mut editor, _dir) = setup()?;
        editor.execute(EditorCommand::SelectObjects(Vec::new()))?;
        let point = ViewportPoint { x: 256., y: 256. };
        let end = ViewportPoint { x: 505., y: 505. };
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Down {
                primary: false,
                point,
                shift: false,
                alt: false,
            },
        )?;
        assert!(editor.document().unwrap().context().selections.is_empty());
        if move_event {
            crate::support::pointer_input(
                &mut editor,
                CanvasInput::Move {
                    point: end,
                    left_down: true,
                },
            )?;
            assert_eq!(editor.overlay().marquee, Some((point, end)));
            assert!(editor.document().unwrap().context().selections.is_empty());
        }
        crate::support::pointer_input(&mut editor, CanvasInput::Up { point: end })?;
        // This rectangle contains only part of each mesh, so it selects neither.
        assert!(editor.document().unwrap().context().selections.is_empty());
        assert!(editor.overlay().marquee.is_none());
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        assert!(!editor.document().unwrap().has_pending_edit());
    }
    Ok(())
}

#[test]
fn surface_marquee_uses_original_component_selection_and_shift() -> anyhow::Result<()> {
    for shift in [false, true] {
        let (mut editor, _dir) = setup()?;
        let vertex = editor.overlay().vertices[0].position;
        click(&mut editor, vertex, false)?;
        let selection = editor.document().unwrap().context().selections.clone();
        let point = ViewportPoint { x: 256., y: 256. };
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Down {
                primary: false,
                point,
                shift,
                alt: false,
            },
        )?;
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Move {
                point: ViewportPoint { x: 280., y: 280. },
                left_down: true,
            },
        )?;
        assert!(editor.overlay().marquee.is_some());
        // Returning to the press position cannot turn the gesture into a click.
        crate::support::pointer_input(
            &mut editor,
            CanvasInput::Move {
                point,
                left_down: true,
            },
        )?;
        assert_eq!(editor.overlay().marquee, Some((point, point)));
        crate::support::pointer_input(&mut editor, CanvasInput::Up { point })?;
        assert_eq!(editor.document().unwrap().context().selections, selection);
        assert_eq!(
            editor
                .overlay()
                .vertices
                .iter()
                .filter(|v| v.selected)
                .count(),
            usize::from(shift)
        );
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    }
    Ok(())
}
#[test]
fn object_miss_clears_selection_even_with_shift() -> anyhow::Result<()> {
    let (doc, _dir, warp, bone, _) = rich_document()?;
    let mesh = doc.context().selection.clone().unwrap();
    let mut editor = crate::support::editor_from_document(doc);
    editor.reset_view();
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    let frame = shown(&mut editor)?;
    let miss = ViewportPoint { x: -100., y: -100. };
    for object in [
        mesh,
        ObjectRef::new(ObjectKind::Deformer, warp),
        ObjectRef::new(ObjectKind::Bone, bone),
    ] {
        for shift in [false, true] {
            editor.execute(EditorCommand::SelectObject(object.clone()))?;
            assert!(editor.canvas_components().is_empty());
            assert!(
                frame
                    .geometry
                    .hit(
                        miss,
                        frame.transform,
                        &[object.clone()],
                        ToolId::Select,
                        DeformerVisibility::default(),
                    )
                    .is_none()
            );
            click(&mut editor, miss, shift)?;
            let doc = editor.document().unwrap();
            assert!(doc.context().selections.is_empty());
            assert!(doc.context().selection.is_none());
            assert!(doc.context().inspected.is_none());
            assert_eq!(doc.history_lengths(), (0, 0));
            assert!(editor.overlay().vertices.is_empty());
            editor.execute(EditorCommand::SelectObject(object.clone()))?;
            assert!(editor.overlay().vertices.iter().all(|v| !v.selected));
        }
    }
    Ok(())
}
#[test]
fn texture_alpha_picking_matches_renderer_v_orientation_for_surfaces_and_masks()
-> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_two_layers()?;
    let mut source = pixel_scene(&mut doc)?;
    // Decoded pixels and Drawable UVs are top-down. A horizontally
    // asymmetric texture alone cannot expose a V inversion.
    let mut textures = source.textures.to_vec();
    textures.push(SceneTexture {
        asset_id: "vertical-cutout".into(),
        cache_key: "vertical-cutout".into(),
        width: 1,
        height: 2,
        rgba: vec![255, 255, 255, 255, 255, 255, 255, 0].into(),
    });
    source.textures = textures.into();
    let bottom = source.viewport_frame.drawables[0].id.clone();
    let top = source.viewport_frame.drawables[1].id.clone();
    let frame = Arc::make_mut(&mut source.viewport_frame);
    // Set UVs explicitly in the renderer's convention for this diamond fixture.
    for d in &mut frame.drawables {
        d.uvs = d
            .positions
            .iter()
            .map(|p| {
                let p = zipzi_editor_core::ModelPoint { x: p.x, y: p.y };
                Vec2::new((p.x - 24.) / 208., (p.y - 24.) / 208.)
            })
            .collect();
    }
    frame.drawables[1].texture_asset_id = "vertical-cutout".into();
    let upper = ModelPoint { x: 128., y: 64. };
    let lower = ModelPoint { x: 128., y: 192. };
    let scene = CanvasScene::new(&doc, source.clone());
    assert_eq!(scene.mesh_hits(upper), [top.clone(), bottom.clone()]);
    assert_eq!(scene.mesh_hits(lower), [bottom.clone()]);

    // The same conversion must apply to mask sources, including inverted masks.
    let frame = Arc::make_mut(&mut source.viewport_frame);
    frame.drawables[0].texture_asset_id = "vertical-cutout".into();
    frame.drawables[1].texture_asset_id = "solid".into();
    frame.drawables[1].masks = vec![bottom.clone()];
    let scene = CanvasScene::new(&doc, source.clone());
    assert_eq!(scene.mesh_hits(upper), [top.clone(), bottom.clone()]);
    assert!(scene.mesh_hits(lower).is_empty());
    Arc::make_mut(&mut source.viewport_frame).drawables[1].inverted_mask = true;
    let scene = CanvasScene::new(&doc, source);
    assert_eq!(scene.mesh_hits(upper), [bottom]);
    assert_eq!(scene.mesh_hits(lower), [top]);
    Ok(())
}
#[test]
fn alpha_holes_pass_through_and_mask_inversion_changes_candidates() -> anyhow::Result<()> {
    let (mut doc, _) = support::sample_document_with_two_layers()?;
    let mut source = pixel_scene(&mut doc)?;
    let bottom = source.viewport_frame.drawables[0].id.clone();
    let top = source.viewport_frame.drawables[1].id.clone();
    Arc::make_mut(&mut source.viewport_frame).drawables[1].texture_asset_id = "cutout".into();
    let scene = CanvasScene::new(&doc, source.clone());
    assert_eq!(
        scene.mesh_hits(ModelPoint { x: 70., y: 128. }),
        [bottom.clone()]
    );
    assert_eq!(
        scene.mesh_hits(ModelPoint { x: 190., y: 128. }),
        [top.clone(), bottom.clone()]
    );
    let f = Arc::make_mut(&mut source.viewport_frame);
    f.drawables[0].texture_asset_id = "cutout".into();
    f.drawables[1].texture_asset_id = "solid".into();
    f.drawables[1].masks = vec![bottom.clone()];
    assert!(
        CanvasScene::new(&doc, source.clone())
            .mesh_hits(ModelPoint { x: 70., y: 128. })
            .is_empty()
    );
    Arc::make_mut(&mut source.viewport_frame).drawables[1].inverted_mask = true;
    let scene = CanvasScene::new(&doc, source);
    assert_eq!(scene.mesh_hits(ModelPoint { x: 70., y: 128. }), [top]);
    assert_eq!(scene.mesh_hits(ModelPoint { x: 190., y: 128. }), [bottom]);
    Ok(())
}
#[test]
fn alpha_cutoff_passes_through_surfaces_but_not_selected_vertex_handles() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_two_layers()?;
    let mut source = pixel_scene(&mut doc)?;
    let bottom = source.viewport_frame.drawables[0].id.clone();
    let top = source.viewport_frame.drawables[1].id.clone();
    Arc::make_mut(&mut source.viewport_frame).drawables[1].texture_asset_id = "edge".into();
    let sample = ModelPoint { x: 70., y: 128. };
    let t = ViewportTransform::new(
        ViewportMetrics {
            width: 512.,
            height: 512.,
            scale_factor: 1.,
        },
        ViewState {
            zoom: 1.,
            pan: ViewportPoint::default(),
        },
    )
    .unwrap();
    for alpha in [0, 1, 2] {
        source.textures = vec![texture("solid", [255, 255]), texture("edge", [alpha, 255])].into();
        let scene = CanvasScene::new(&doc, source.clone());
        let expected = if alpha <= 1 { &bottom } else { &top };
        assert_eq!(scene.mesh_hits(sample).first(), Some(expected));
        let mesh = scene.mesh(&top).unwrap();
        let &(id, vertex) = mesh
            .vertices
            .iter()
            .min_by(|a, b| a.1.x.total_cmp(&b.1.x))
            .unwrap();
        let object = ObjectRef::new(ObjectKind::Mesh, &top);
        assert_eq!(
            scene.hit(
                t.to_viewport(vertex),
                t,
                std::slice::from_ref(&object),
                ToolId::Select,
                DeformerVisibility::default()
            ),
            Some(HitTarget::Component(ComponentRef { object, id }))
        );
    }
    Ok(())
}

#[test]
fn offscreen_plan_overrides_flat_rank_and_applies_group_alpha() -> anyhow::Result<()> {
    let (mut doc, _) = support::sample_document_with_two_layers()?;
    let mut source = pixel_scene(&mut doc)?;
    let bottom = source.viewport_frame.drawables[0].id.clone();
    let top = source.viewport_frame.drawables[1].id.clone();
    let f = Arc::make_mut(&mut source.viewport_frame);
    f.drawables[0].render_order = 999;
    f.drawables[1].render_order = 0;
    f.offscreens = vec![OffscreenFrame {
        id: "group".into(),
        enabled: true,
        opacity: 1.,
        ..Default::default()
    }];
    f.render_plan = vec![
        RenderCommand::DrawMesh {
            mesh_id: bottom.clone(),
        },
        RenderCommand::BeginOffscreen {
            offscreen_id: "group".into(),
        },
        RenderCommand::DrawMesh {
            mesh_id: top.clone(),
        },
        RenderCommand::EndOffscreen {
            offscreen_id: "group".into(),
        },
    ];
    let point = ModelPoint { x: 128., y: 128. };
    assert_eq!(
        CanvasScene::new(&doc, source.clone()).mesh_hits(point),
        [top, bottom.clone()]
    );
    Arc::make_mut(&mut source.viewport_frame).offscreens[0].opacity = 0.;
    assert_eq!(CanvasScene::new(&doc, source).mesh_hits(point), [bottom]);
    Ok(())
}
#[test]
fn shift_selection_and_marquee_share_document_selection_without_history() -> anyhow::Result<()> {
    let (mut editor, _) = setup()?;
    editor.execute(EditorCommand::SelectObjects(Vec::new()))?;
    click(&mut editor, ViewportPoint { x: 256., y: 256. }, true)?;
    assert_eq!(editor.document().unwrap().context().selections.len(), 1);
    click(&mut editor, ViewportPoint { x: 256., y: 256. }, true)?;
    assert!(editor.document().unwrap().context().selections.is_empty());
    click(&mut editor, ViewportPoint { x: 2., y: 2. }, false)?;
    let a = ViewportPoint { x: 5., y: 5. };
    let b = ViewportPoint { x: 505., y: 505. };
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point: a,
            shift: false,
            alt: false,
        },
    )?;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Move {
            point: b,
            left_down: true,
        },
    )?;
    assert!(editor.overlay().marquee.is_some());
    crate::support::pointer_input(&mut editor, CanvasInput::Up { point: b })?;
    assert_eq!(editor.document().unwrap().context().selections.len(), 2);
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    assert!(editor.overlay().marquee.is_none());
    Ok(())
}
#[test]
fn tool_state_is_per_document_and_vertex_click_opens_no_candidate() -> anyhow::Result<()> {
    let (mut editor, _) = setup()?;
    let first = editor.active_id().unwrap();
    editor.dispatch(editor.command(CommandId::GlueTool))?;
    let p = editor.overlay().vertices[0].position;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point: p,
            shift: false,
            alt: false,
        },
    )?;
    assert!(!editor.document().unwrap().has_pending_edit());
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Move {
            point: ViewportPoint {
                x: p.x + 1.,
                y: p.y,
            },
            left_down: true,
        },
    )?;
    assert!(!editor.document().unwrap().has_pending_edit());
    editor.new_document()?;
    assert_eq!(editor.active_tool(), ToolId::Select);
    editor.activate(first)?;
    assert_eq!(editor.active_tool(), ToolId::Glue);
    assert!(!editor.gesture_active());
    Ok(())
}
#[test]
fn setup_baseform_skips_interpolation_and_nonzero_blend_without_resetting_inputs()
-> anyhow::Result<()> {
    let (mut doc, _dir) = support::rectangle_document(true)?;
    let mesh = doc.selected_id().unwrap().to_string();
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    doc.set_preview_parameter(&id(904), 0.5)?;
    doc.set_preview_parameter(&id(906), 1.)?;
    let base = doc.skeletal_document().mesh(&mesh).unwrap().base_positions[1].x;
    let mut editor = support::editor_from_document(doc);
    let active = editor.active_id().unwrap();
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    // Vertex 1 is outside the seam. Pose contributes 5 and Blend contributes 2.
    let x = |e: &mut Editor| -> anyhow::Result<f32> {
        Ok(shown(e)?.geometry.mesh(&mesh).unwrap().vertices[1].1.x)
    };
    assert_eq!(x(&mut editor)?, base);
    editor.open_character_axis(active, &id(904))?;
    assert_eq!(x(&mut editor)?, base + 7.);
    editor.enter_setup(active)?;
    assert_eq!(x(&mut editor)?, base);
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn setup_baseform_warp_nudge_preserves_interpolated_lattice() -> anyhow::Result<()> {
    let (mut editor, _dir, object, axis) = bound_deformer_editor(false, false)?;
    let active = editor.active_id().unwrap();
    editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: axis.clone(),
        value: 0.5,
    })?;
    let sampled = control_points(&mut editor, &object)?;
    let baseline = editor.document().unwrap().skeletal_document();
    editor.enter_setup(active)?;
    let base = control_points(&mut editor, &object)?;
    editor.nudge_selection(
        editor.primary_viewport_binding().unwrap(),
        ModelVector { x: 1., y: 0. },
    )?;
    let changed = control_points(&mut editor, &object)?;
    assert_ne!(changed, base);
    let after = editor.document().unwrap().skeletal_document();
    assert_eq!(
        baseline.warp_binding(&object.id),
        after.warp_binding(&object.id)
    );
    editor.open_character_axis(active, &axis)?;
    assert_eq!(control_points(&mut editor, &object)?, sampled);
    editor.enter_setup(active)?;
    assert_eq!(control_points(&mut editor, &object)?, changed);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(control_points(&mut editor, &object)?, base);
    Ok(())
}

#[test]
fn bound_mesh_edits_and_inserts_the_current_keyform_atomically() -> anyhow::Result<()> {
    let (doc, _dir) = support::sample_document_with_binding(true)?;
    let base = doc.selected_vertex_positions();
    let param = doc.parameters()[0].id.clone();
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
    let frame = shown(&mut editor)?;
    let center = frame.transform.to_viewport(ModelPoint { x: 128., y: 128. });
    click(&mut editor, center, false)?;
    let p = editor.overlay().vertices[0].position;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point: p,
            shift: false,
            alt: false,
        },
    )?;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Up {
            point: ViewportPoint {
                x: p.x + 12.,
                y: p.y,
            },
        },
    )?;
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    assert_eq!(
        editor.document().unwrap().selected_vertex_positions(),
        base,
        "base positions must remain untouched"
    );
    editor.execute(EditorCommand::Undo)?;
    editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: param,
        value: 0.5,
    })?;
    shown(&mut editor)?;
    let p = editor.overlay().vertices[0].position;
    assert!(editor.overlay().vertices.iter().all(|v| v.editable));
    let keyed = |e: &Editor| {
        e.document()
            .unwrap()
            .parameter_timeline()
            .unwrap()
            .has_keyform(0)
    };
    click(&mut editor, p, false)?;
    assert!(!keyed(&editor));
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 1));
    shown(&mut editor)?;
    drag(
        &mut editor,
        p,
        ViewportPoint {
            x: p.x + 12.,
            y: p.y,
        },
        false,
    )?;
    assert!(keyed(&editor));
    assert_eq!(editor.document().unwrap().selected_vertex_positions(), base);
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    editor.execute(EditorCommand::Undo)?;
    assert!(!keyed(&editor));
    Ok(())
}

#[test]
fn parameter_canvas_mesh_creates_or_extends_only_the_chosen_source() -> anyhow::Result<()> {
    for deform in [false, true] {
        let (doc, _dir) = support::sample_document_with_bound_and_unbound_layers()?;
        let axis = doc.parameters()[0].id.clone();
        let model = doc.skeletal_document();
        let mesh = model
            .mesh_order()
            .iter()
            .find(|id| model.binding_for_mesh(id).is_some() == deform)
            .unwrap()
            .clone();
        let object = ObjectRef::new(ObjectKind::Mesh, &mesh);
        let mut editor = support::editor_from_document(doc);
        let id = editor.active_id().unwrap();
        editor.open_character_axis(id, &axis)?;
        editor.inspect_authoring_object(id, object.clone())?;
        let timeline = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
        if deform {
            editor.add_parameter_property(
                id,
                timeline(&editor).source(),
                &TimelineChannelId::Property(zipzi_core::function::PropertyKey::MeshGeometry {
                    mesh: mesh.clone(),
                }),
            )?;
            let view = timeline(&editor);
            let row = view
                .rows
                .iter()
                .find(|r| r.kind == ParameterGridKind::Deform)
                .unwrap();
            editor.select_parameter_row(
                id,
                view.source(),
                ParameterRowId::Grid(row.binding.clone()),
                false,
            )?;
        }
        editor.locate_function_input(id, 0.5)?;
        let has_key = |e: &Editor| {
            let view = timeline(e);
            view.rows.iter().enumerate().any(|(i, r)| {
                r.target == object
                    && (r.kind == ParameterGridKind::Deform) == deform
                    && view.has_keyform(i)
            })
        };
        let before = editor.document().unwrap().history_lengths();
        assert!(!has_key(&editor));
        editor.set_canvas_metrics(ViewportMetrics {
            width: 512.,
            height: 512.,
            scale_factor: 1.,
        });
        shown(&mut editor)?;
        let start = editor.overlay().vertices[0].position;
        let end = ViewportPoint {
            x: start.x + 12.,
            ..start
        };
        drag(&mut editor, start, end, false)?;
        assert!(has_key(&editor));
        let after = editor.document().unwrap().skeletal_document();
        assert_eq!(after.mesh(&mesh), model.mesh(&mesh));
        if deform {
            assert_eq!(after.binding_for_mesh(&mesh), model.binding_for_mesh(&mesh));
        }
        shown(&mut editor)?;
        assert!((editor.overlay().vertices[0].position.x - end.x).abs() < 0.01);
        assert_eq!(editor.document().unwrap().history_lengths().0, before.0 + 1);
        if !deform {
            // An ordinary grid controls visibility as well as vertex positions.
            // The first gesture must leave the mesh drawable away from the cursor.
            for input in [0., 0.499, 0.501, 1.] {
                editor.locate_function_input(id, input)?;
                let frame = editor.preview()?.scene.viewport_frame;
                let drawable = frame.drawables.iter().find(|d| d.id == mesh).unwrap();
                assert!(
                    drawable.enabled && drawable.visible && drawable.opacity > 0.,
                    "hidden at {input}"
                );
                if input == 0. || input == 1. {
                    assert_eq!(
                        drawable.positions,
                        model.mesh(&mesh).unwrap().base_positions
                    );
                }
            }
            editor.locate_function_input(id, 0.5)?;
        }
        editor.execute(EditorCommand::Undo)?;
        assert!(!has_key(&editor));
        assert_eq!(
            editor
                .document()
                .unwrap()
                .skeletal_document()
                .binding_for_mesh(&mesh),
            model.binding_for_mesh(&mesh)
        );
    }
    Ok(())
}

#[test]
fn parameter_canvas_first_drag_at_a_limit_keeps_the_other_limit_unchanged() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_binding(false)?;
    let mesh = doc.context().selection.clone().unwrap();
    let axis = doc.create_parameter(ParameterDraft {
        minimum: -1.,
        maximum: 1.,
        ..Default::default()
    })?;
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &axis)?;
    editor.inspect_authoring_object(id, mesh.clone())?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    for endpoint in [-1., 1.] {
        editor.locate_function_input(id, endpoint)?;
        shown(&mut editor)?;
        let start = editor.overlay().vertices[0].position;
        let end = ViewportPoint {
            x: start.x + 12.,
            ..start
        };
        drag(&mut editor, start, end, false)?;
        let view = editor.document().unwrap().parameter_timeline().unwrap();
        assert_eq!(view.rows[0].axes[0].keys, [-1., 1.]);
        shown(&mut editor)?;
        assert!((editor.overlay().vertices[0].position.x - end.x).abs() < 0.01);
        editor.locate_function_input(id, -endpoint)?;
        shown(&mut editor)?;
        assert_eq!(editor.overlay().vertices[0].position, start);
        editor.execute(EditorCommand::Undo)?;
    }
    Ok(())
}

#[test]
fn parameter_canvas_drags_write_the_upper_endpoint_of_a_repeating_axis() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_binding(false)?;
    let mesh = doc.context().selection.clone().unwrap();
    let axis = doc.create_parameter(ParameterDraft {
        repeat: true,
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })?;
    doc.select_object(mesh.clone())?;
    doc.edit_selected_parameter_keyforms(&axis, ParameterKeyformAction::AddEndpoints)?;
    let model = doc.skeletal_document();
    let before = model.binding_for_mesh(&mesh.id).unwrap();
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &axis)?;
    editor.locate_function_input(id, 1.)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    shown(&mut editor)?;
    let start = editor.overlay().vertices[0].position;
    drag(
        &mut editor,
        start,
        ViewportPoint {
            x: start.x + 12.,
            ..start
        },
        false,
    )?;
    let after = editor.document().unwrap().skeletal_document();
    let written = after.binding_for_mesh(&mesh.id).unwrap();
    assert_eq!(before.columns.positions(0), written.columns.positions(0));
    assert_ne!(before.columns.positions(1), written.columns.positions(1));
    Ok(())
}

#[test]
fn parameter_canvas_keys_mixed_mesh_selection_together_and_respects_locks() -> anyhow::Result<()> {
    let (doc, _dir) = support::sample_document_with_bound_and_unbound_layers()?;
    let axis = doc.parameters()[0].id.clone();
    let model = doc.skeletal_document();
    let meshes = model
        .mesh_order()
        .iter()
        .map(|m| ObjectRef::new(ObjectKind::Mesh, m))
        .collect::<Vec<_>>();
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &axis)?;
    let input = 0.332;
    editor.locate_function_input(id, input)?;
    editor.execute(EditorCommand::SelectObjects(meshes.clone()))?;
    let binding = editor.primary_viewport_binding().unwrap();
    editor.key_viewport_selection(binding)?;
    editor.key_viewport_selection(binding)?;
    let doc = editor.document().unwrap();
    assert_eq!(doc.history_lengths(), (1, 0));
    let view = doc.parameter_timeline().unwrap();
    assert_eq!(view.rows.len(), 2);
    assert!(view.has_keyform(0) && view.has_keyform(1));
    let keyed = doc.skeletal_document();
    for row in view.rows.iter() {
        assert_eq!(row.axes[0].keys, [0., input, 1.]);
        let mesh = &row.target.id;
        if model.binding_for_mesh(mesh).is_none() {
            let grid = keyed.binding_for_mesh(mesh).unwrap();
            for slot in 0..3 {
                assert_eq!(
                    grid.columns.positions(slot).unwrap(),
                    model.mesh(mesh).unwrap().base_positions.as_slice()
                );
            }
        }
    }
    editor.execute(EditorCommand::Undo)?;
    editor.nudge_selection(binding, ModelVector { x: 4., y: 0. })?;
    let doc = editor.document().unwrap();
    assert_eq!(doc.history_lengths(), (1, 0));
    let view = doc.parameter_timeline().unwrap();
    assert_eq!(view.rows.len(), 2);
    assert!(view.has_keyform(0) && view.has_keyform(1));
    for mesh in &meshes {
        assert_eq!(doc.skeletal_document().mesh(&mesh.id), model.mesh(&mesh.id));
    }
    editor.execute(EditorCommand::Undo)?;
    editor.execute(EditorCommand::SetObjectsLocked {
        objects: vec![meshes[1].clone()],
        locked: true,
    })?;
    let before = editor.document().unwrap().history_lengths();
    assert!(editor.key_viewport_selection(binding).is_err());
    let doc = editor.document().unwrap();
    assert_eq!(doc.history_lengths(), before);
    for mesh in meshes {
        assert_eq!(
            doc.skeletal_document().binding_for_mesh(&mesh.id),
            model.binding_for_mesh(&mesh.id)
        );
    }
    Ok(())
}

fn assert_read_only_points_cannot_be_selected(editor: &mut Editor) -> anyhow::Result<()> {
    let objects = editor.document().unwrap().context().selections.clone();
    for tool in [ToolId::Select, ToolId::Lasso] {
        editor.execute(EditorCommand::SetTool(tool))?;
        let vertices = editor.overlay().vertices.clone();
        assert!(!vertices.is_empty());
        assert!(vertices.iter().all(|v| !v.editable));
        for shift in [false, true] {
            let point = vertices[0].position;
            crate::support::pointer_input(
                editor,
                CanvasInput::Move {
                    point,
                    left_down: false,
                },
            )?;
            assert!(editor.canvas_hover_hint().is_some());
            click(editor, point, shift)?;
            assert!(editor.overlay().vertices.iter().all(|v| !v.selected));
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
            select_area(editor, min, max, shift, false)?;
            assert!(editor.overlay().vertices.iter().all(|v| !v.selected));
            if objects[0].kind == ObjectKind::Mesh {
                assert_eq!(editor.document().unwrap().context().selections, objects);
            } else {
                // Without a selected control, a Warp marquee targets whole deformers.
                assert!(
                    editor
                        .document()
                        .unwrap()
                        .context()
                        .selections
                        .contains(&objects[0])
                );
                editor.execute(EditorCommand::SelectObjects(objects.clone()))?;
            }
        }
    }
    Ok(())
}

#[test]
fn selection_tools_skip_read_only_warp_grid_and_bezier_points() -> anyhow::Result<()> {
    let (mut editor, _dir, object, parameter) = bound_deformer_editor(false, false)?;
    editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: parameter.clone(),
        value: 0.5,
    })?;
    let id = editor.active_id().unwrap();
    editor.enter_setup(id)?;
    shown(&mut editor)?;
    assert!(editor.overlay().vertices.iter().any(|v| v.editable));
    // Interpolated lattice on another axis cannot be auto-keyed here.
    editor.execute(EditorCommand::CreateParameter(Default::default()))?;
    let other = editor
        .document()
        .unwrap()
        .parameters()
        .into_iter()
        .find(|p| p.id != parameter)
        .unwrap()
        .id;
    editor.open_character_axis(id, &other)?;
    editor.execute(EditorCommand::SelectObject(object))?;
    let history = editor.document().unwrap().history_lengths();
    editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: parameter.clone(),
        value: 0.5,
    })?;
    shown(&mut editor)?;
    let vertex = editor.overlay().vertices[0].position;
    click(&mut editor, vertex, false)?;
    assert!(editor.canvas_components().is_empty());
    assert!(editor.overlay().vertices.iter().all(|v| !v.selected));
    editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: parameter.clone(),
        value: 0.,
    })?;
    shown(&mut editor)?;
    editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: parameter,
        value: 0.5,
    })?;
    shown(&mut editor)?;
    assert_read_only_points_cannot_be_selected(&mut editor)?;
    assert_eq!(editor.document().unwrap().history_lengths(), history);

    Ok(())
}

#[test]
fn deselect_command_clears_all_selection_and_cancel_gesture_preserves_selection()
-> anyhow::Result<()> {
    let (mut editor, _) = setup()?;
    assert_eq!(editor.active_tool(), ToolId::Select);

    // Initial state has selection from setup.
    assert!(!editor.document().unwrap().context().selections.is_empty());

    // CancelGesture when idle does NOT clear selection.
    editor.dispatch(editor.command(CommandId::CancelGesture))?;
    assert!(!editor.document().unwrap().context().selections.is_empty());

    // Deselect command clears all selections and vertex overlays.
    assert!(editor.command_available(editor.command(CommandId::Deselect)));
    editor.dispatch(editor.command(CommandId::Deselect))?;
    assert!(editor.document().unwrap().context().selections.is_empty());
    assert!(editor.document().unwrap().context().selection.is_none());
    assert!(editor.overlay().vertices.is_empty());
    assert!(!editor.command_available(editor.command(CommandId::Deselect)));

    // Selecting an object again and vertices.
    let top = editor
        .layers()
        .into_iter()
        .find(|l| l.name == "Second")
        .unwrap()
        .id;
    editor.execute(EditorCommand::SelectObject(ObjectRef::new(
        ObjectKind::Mesh,
        top.clone(),
    )))?;
    assert!(!editor.document().unwrap().context().selections.is_empty());

    let vertex_pos = editor.overlay().vertices[0].position;
    click(&mut editor, vertex_pos, false)?;
    assert!(
        !editor
            .document()
            .unwrap()
            .selected_vertex_positions()
            .is_empty()
    );

    // Start an in-flight vertex drag gesture.
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point: vertex_pos,
            shift: false,
            alt: false,
        },
    )?;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Move {
            point: ViewportPoint {
                x: vertex_pos.x + 20.,
                y: vertex_pos.y + 20.,
            },
            left_down: true,
        },
    )?;
    assert!(editor.gesture_active());

    // CancelGesture cancels the in-flight drag gesture but preserves selection.
    editor.dispatch(editor.command(CommandId::CancelGesture))?;
    assert!(!editor.gesture_active());
    assert!(!editor.document().unwrap().context().selections.is_empty());
    assert!(
        !editor
            .document()
            .unwrap()
            .selected_vertex_positions()
            .is_empty()
    );

    // First clear the selected points, then clear the object.
    assert!(!editor.canvas_components().is_empty());
    editor.dispatch(editor.command(CommandId::Deselect))?;
    assert!(editor.canvas_components().is_empty());
    assert_eq!(editor.document().unwrap().selected_id(), Some(top.as_str()));
    editor.dispatch(editor.command(CommandId::Deselect))?;
    assert!(editor.document().unwrap().context().selections.is_empty());
    assert!(
        editor
            .document()
            .unwrap()
            .selected_vertex_positions()
            .is_empty()
    );
    assert!(editor.overlay().vertices.is_empty());

    Ok(())
}

#[test]
fn glue_original_points_switch_refreshes_controls_and_keeps_final_artwork() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::rectangle_document(true)?;
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    doc.select(&id(909))?;
    // Separate the two base endpoints without relying on a parameter pose.
    let address = doc.scene_content_address(
        &id(909),
        zipzi_sdk::SceneContentTarget::VertexPosition {
            vertex_id: 0,
            shape: zipzi_sdk::ShapeTarget::Base,
        },
    )?;
    let zipzi_sdk::SceneContentValue::Point(mut point) = address.value.1 else {
        unreachable!()
    };
    point.x += 20.;
    let plan =
        doc.plan_scene_content_patch(&address, zipzi_sdk::SceneContentValue::Point(point))?;
    doc.execute_scene_content(&plan)?;
    let history = doc.history_lengths().0;
    let mut editor = crate::support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    let final_frame = shown(&mut editor)?;
    let final_point = editor.overlay().vertices[0].position;
    assert_eq!(
        editor.overlay().glues[0]
            .points
            .iter()
            .map(|p| p.state)
            .collect::<Vec<_>>(),
        vec![GluePointState::Reference, GluePointState::Editable]
    );
    editor.execute(EditorCommand::ToggleOriginalPoints)?;
    assert!(
        editor.preview_if_needed()?.is_some(),
        "changing control mode must request a fresh frame"
    );
    let raw_frame = shown(&mut editor)?;
    let raw_point = editor.overlay().vertices[0].position;
    assert_ne!(final_point, raw_point);
    assert_eq!(
        final_frame.geometry.source.viewport_frame.drawables,
        raw_frame.geometry.source.viewport_frame.drawables
    );
    let before = editor.document().unwrap().selected_vertex_positions();
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point: raw_point,
            shift: false,
            alt: false,
        },
    )?;
    let end = ViewportPoint {
        x: raw_point.x + 12.,
        y: raw_point.y,
    };
    crate::support::pointer_input(&mut editor, CanvasInput::Up { point: end })?;
    let after = editor.document().unwrap().selected_vertex_positions();
    let delta = 12. / raw_frame.transform.scale;
    assert!((after[0].1.x - before[0].1.x - delta).abs() < 0.003);
    assert_eq!(
        editor.document().unwrap().history_lengths(),
        (history + 1, 0)
    );
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor.document().unwrap().selected_vertex_positions(),
        before
    );
    editor.execute(EditorCommand::ToggleOriginalPoints)?;
    shown(&mut editor)?;
    assert_eq!(editor.overlay().vertices[0].position, final_point);
    Ok(())
}

#[test]
fn glue_drag_keeps_last_valid_preview_when_inverse_cannot_continue() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::rectangle_document(true)?;
    doc.select(&uuid::Uuid::from_u128(909).to_string())?;
    let mut editor = crate::support::editor_from_document(doc);
    editor.reset_view();
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    shown(&mut editor)?;
    let start = editor.overlay().vertices[0].position;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point: start,
            shift: false,
            alt: false,
        },
    )?;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Move {
            point: ViewportPoint {
                x: start.x + 10.,
                y: start.y,
            },
            left_down: true,
        },
    )?;
    let accepted = editor.document().unwrap().selected_vertex_positions();
    let invalid = ViewportPoint {
        x: f32::MAX,
        y: start.y,
    };
    assert!(!crate::support::pointer_input(
        &mut editor,
        CanvasInput::Move {
            point: invalid,
            left_down: true
        }
    )?);
    assert!(editor.gesture_active());
    assert!(
        editor
            .overlay()
            .feedback
            .interaction_label
            .as_deref()
            .is_some_and(|s| s.contains("finite"))
    );
    assert_eq!(
        editor.document().unwrap().selected_vertex_positions(),
        accepted
    );
    crate::support::pointer_input(&mut editor, CanvasInput::Up { point: invalid })?;
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    assert_eq!(
        editor.document().unwrap().selected_vertex_positions(),
        accepted
    );
    Ok(())
}
