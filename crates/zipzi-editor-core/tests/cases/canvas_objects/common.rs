use super::super::support::{self, present_canvas as shown};
use std::sync::Arc;
use zipzi_core::Vec2;
use zipzi_editor_core::*;

pub(super) fn setup() -> anyhow::Result<(Editor, tempfile::TempDir)> {
    let (doc, dir) = support::sample_document_with_two_layers()?;
    let mut editor = crate::support::editor_from_document(doc);
    // Fixed pixel/source-unit assertions use an explicit 100% view.
    editor.reset_view();
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 2.,
    });
    // Center the fixture's artwork explicitly; reset now centers the model origin.
    editor.pan_by(ViewportPoint { x: -128., y: 128. });
    shown(&mut editor)?;
    Ok((editor, dir))
}
pub(super) fn select_first_control(editor: &mut Editor) -> anyhow::Result<()> {
    shown(editor)?;
    let point = editor
        .overlay()
        .vertices
        .iter()
        .find(|v| v.editable)
        .unwrap()
        .position;
    click(editor, point, false)?;
    assert_eq!(editor.canvas_components().len(), 1);
    Ok(())
}

pub(super) fn click(editor: &mut Editor, p: ViewportPoint, shift: bool) -> anyhow::Result<()> {
    crate::support::pointer_input(
        editor,
        CanvasInput::Down {
            primary: false,
            point: p,
            shift,
            alt: false,
        },
    )?;
    crate::support::pointer_input(editor, CanvasInput::Up { point: p })?;
    Ok(())
}

pub(super) fn select_area(
    editor: &mut Editor,
    min: ViewportPoint,
    max: ViewportPoint,
    shift: bool,
    alt: bool,
) -> anyhow::Result<()> {
    crate::support::pointer_input(
        editor,
        CanvasInput::Down {
            primary: false,
            point: min,
            shift,
            alt,
        },
    )?;
    let end = if editor.active_tool() == ToolId::Lasso {
        for point in [ViewportPoint { x: max.x, y: min.y }, max] {
            assert!(!crate::support::pointer_input(
                editor,
                CanvasInput::Move {
                    point,
                    left_down: true
                }
            )?);
        }
        ViewportPoint { x: min.x, y: max.y }
    } else {
        max
    };
    assert!(!crate::support::pointer_input(
        editor,
        CanvasInput::Up { point: end }
    )?);
    assert!(!editor.gesture_active());
    assert!(!editor.document().unwrap().has_pending_edit());
    Ok(())
}
pub(super) fn texture(id: &str, alpha: [u8; 2]) -> SceneTexture {
    SceneTexture {
        asset_id: id.into(),
        cache_key: id.into(),
        width: 2,
        height: 1,
        rgba: vec![255, 255, 255, alpha[0], 255, 255, 255, alpha[1]].into(),
    }
}
pub(super) fn pixel_scene(doc: &mut Document) -> anyhow::Result<SceneSnapshot> {
    let mut source = doc.snapshot()?;
    let f = Arc::make_mut(&mut source.viewport_frame);
    for d in &mut f.drawables {
        d.texture_asset_id = "solid".into();
    }
    source.textures = vec![texture("solid", [255, 255]), texture("cutout", [0, 255])].into();
    Ok(source)
}

pub(super) fn rich_document()
-> anyhow::Result<(Document, tempfile::TempDir, String, String, String)> {
    rich_document_with_canvas(zipzi_core::Canvas::new(256., 256., Vec2::new(0., 0.), 1.))
}
pub(super) fn rich_document_with_canvas(
    canvas: zipzi_core::Canvas,
) -> anyhow::Result<(Document, tempfile::TempDir, String, String, String)> {
    use zipzi_core::{
        Mesh, Part, PreciseVec2, RotationPose, RotationTransform, Transform, TransformData,
        WarpTransform,
    };
    let dir = tempfile::tempdir()?;
    let asset_path = dir.path().join("a.png");
    std::fs::write(&asset_path, include_bytes!("../../fixtures/accent.png"))?;
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    let mut s = crate::support::fixture_session(&id(1), canvas)?;
    crate::support::publish_fixture(&mut s, "fixture", |e| {
        crate::support::insert_image(e, crate::support::image_fixture(&id(2), "a", &asset_path)?)?;
        crate::support::insert_fixture_part(
            e,
            Part {
                id: id(3),
                name: "Part".into(),
                ..Default::default()
            },
        )?;
        crate::support::insert_transform(
            e,
            Transform {
                id: id(4),
                name: "Warp".into(),
                data: TransformData::Warp(WarpTransform {
                    bezier: None,
                    rows: 1,
                    columns: 1,
                    quad: true,
                    points: vec![
                        Vec2::new(32., 32.),
                        Vec2::new(224., 32.),
                        Vec2::new(32., 224.),
                        Vec2::new(224., 224.),
                    ],
                }),
                ..Default::default()
            },
        )?;
        crate::support::insert_transform(
            e,
            Transform {
                id: id(5),
                name: "Rotation".into(),
                data: TransformData::Rotation(RotationTransform {
                    base_angle: 0.,
                    pose: RotationPose {
                        origin: PreciseVec2::new(128., 128.),
                        ..Default::default()
                    },
                }),
                ..Default::default()
            },
        )?;
        crate::support::insert_fixture_mesh(
            e,
            Mesh {
                id: id(6),
                name: "Mesh".into(),
                texture_asset_id: (id(2)).into(),
                part_id: id(3),
                parent_id: zipzi_core::SpaceParentId::transform(id(4)),
                vertex_ids: vec![10, 11, 12, 13],
                base_positions: vec![
                    Vec2::new(0.1, 0.1),
                    Vec2::new(0.9, 0.1),
                    Vec2::new(0.9, 0.9),
                    Vec2::new(0.1, 0.9),
                ],
                uvs: vec![
                    Vec2::new(0., 0.),
                    Vec2::new(1., 0.),
                    Vec2::new(1., 1.),
                    Vec2::new(0., 1.),
                ],
                triangles: vec![[10, 11, 12], [10, 12, 13]],
                ..Default::default()
            },
        )?;
        Ok(())
    })?;
    let receipt = crate::support::save_fixture(&mut s, &dir.path().join("fixture"))?;
    let mut document = Document::open(&receipt.path)?;
    document.select(&id(6))?;
    Ok((document, dir, id(4), id(5), id(3)))
}

pub(super) fn deformer_editor(
    rotation: bool,
) -> anyhow::Result<(Editor, tempfile::TempDir, ObjectRef)> {
    let (doc, dir, warp, rotate, _) = rich_document()?;
    let object = ObjectRef::new(ObjectKind::Deformer, if rotation { rotate } else { warp });
    let mut editor = crate::support::editor_from_document(doc);
    // Drag distances below are calibrated at 100% on a 2x display.
    editor.reset_view();
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 2.,
    });
    editor.execute(EditorCommand::SelectObject(object.clone()))?;
    editor.execute(EditorCommand::SetTool(ToolId::Select))?;
    shown(&mut editor)?;
    Ok((editor, dir, object))
}
pub(super) fn drag(
    editor: &mut Editor,
    start: ViewportPoint,
    end: ViewportPoint,
    shift: bool,
) -> anyhow::Result<()> {
    crate::support::pointer_input(
        editor,
        CanvasInput::Down {
            primary: false,
            point: start,
            shift,
            alt: false,
        },
    )?;
    crate::support::pointer_input(editor, CanvasInput::Up { point: end })?;
    Ok(())
}

pub(super) fn control_points(
    editor: &mut Editor,
    object: &ObjectRef,
) -> anyhow::Result<Vec<ModelPoint>> {
    Ok(shown(editor)?
        .geometry
        .controls
        .iter()
        .find(|c| &c.object == object)
        .unwrap()
        .points
        .clone())
}

pub(super) fn rotation_scale_pointer(
    center: ViewportPoint,
    start: ViewportPoint,
    ratio: f32,
) -> ViewportPoint {
    let dx = start.x - center.x;
    let dy = start.y - center.y;
    ViewportPoint {
        x: center.x + dx * ratio,
        y: center.y + dy * ratio,
    }
}

pub(super) fn rotation_body_pointer(center: ViewportPoint, tip: ViewportPoint) -> ViewportPoint {
    rotation_scale_pointer(center, tip, 0.5)
}

pub(super) fn bound_deformer_editor(
    rotation: bool,
    reversed: bool,
) -> anyhow::Result<(Editor, tempfile::TempDir, ObjectRef, String)> {
    use zipzi_core::{
        BindingAxis, Parameter, RotationKeyform, RotationPose, RotationTransform, SceneBinding,
        SceneTrack, Transform, TransformData, WarpKeyform, WarpTransform,
    };
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    let dir = tempfile::tempdir()?;
    let mut canvas = zipzi_core::Canvas::new(256., 256., Vec2::new(0., 0.), 1.);
    if reversed {
        canvas.flag = 0;
    } else {
        canvas.flag = 1;
    }
    let mut session = crate::support::fixture_session(&id(21), canvas)?;
    let positions = vec![
        Vec2::new(0.1, 0.1),
        Vec2::new(0.9, 0.1),
        Vec2::new(0.1, 0.9),
        Vec2::new(0.9, 0.9),
    ];
    let pose = RotationPose {
        origin: zipzi_core::PreciseVec2::new(0.5123456789, 0.4123456789),
        ..Default::default()
    };
    crate::support::publish_fixture(&mut session, "fixture", |edit| {
        crate::support::insert_transform(
            edit,
            Transform {
                id: id(22),
                data: TransformData::Warp(WarpTransform {
                    bezier: None,
                    rows: 1,
                    columns: 1,
                    quad: true,
                    points: vec![
                        Vec2::new(20., 30.),
                        Vec2::new(220., 30.),
                        Vec2::new(20., 230.),
                        Vec2::new(220., 230.),
                    ],
                }),
                ..Default::default()
            },
        )?;
        crate::support::insert_transform(
            edit,
            Transform {
                id: id(23),
                parent_id: Some(id(22).into()),
                data: if rotation {
                    TransformData::Rotation(RotationTransform {
                        pose,
                        ..Default::default()
                    })
                } else {
                    TransformData::Warp(WarpTransform {
                        bezier: None,
                        rows: 1,
                        columns: 1,
                        quad: true,
                        points: positions.clone(),
                    })
                },
                ..Default::default()
            },
        )?;
        crate::support::insert_fixture_parameter(
            edit,
            Parameter {
                id: id(24),
                minimum: 0.,
                maximum: 1.,
                default_value: 0.,
                ..Default::default()
            },
        )?;
        edit.create_scene_binding(SceneBinding {
            id: id(25),
            axes: vec![BindingAxis {
                id: Default::default(),
                samples: Default::default(),
                parameter_id: id(24),
                keys: vec![0., 1.],
            }],
            track: if rotation {
                SceneTrack::Rotation {
                    target_id: id(23).into(),
                    keyforms: vec![0., 1.]
                        .into_iter()
                        .map(|v| RotationKeyform {
                            keys: vec![v],
                            rotation: pose,
                            ..Default::default()
                        })
                        .collect(),
                }
            } else {
                SceneTrack::Warp {
                    target_id: id(23).into(),
                    keyforms: vec![0., 1.]
                        .into_iter()
                        .map(|v| WarpKeyform {
                            bezier: None,
                            keys: vec![v],
                            positions: positions.clone(),
                            ..Default::default()
                        })
                        .collect(),
                }
            },
        })?;
        Ok(())
    })?;
    let saved = crate::support::save_fixture(&mut session, &dir.path().join("bound"))?;
    let mut editor = crate::support::editor_from_document(Document::open(&saved.path)?);
    editor.open_character_axis(editor.active_id().unwrap(), &id(24))?;
    let object = ObjectRef::new(ObjectKind::Deformer, id(23));
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 2.,
    });
    editor.execute(EditorCommand::SelectObject(object.clone()))?;
    editor.execute(EditorCommand::SetTool(ToolId::Select))?;
    shown(&mut editor)?;
    Ok((editor, dir, object, id(24)))
}

/// Curve tests opt into a baked lattice that can express intermediate curvature.
pub(super) fn explicit_warp_grid(
    editor: &mut Editor,
    dir: &tempfile::TempDir,
    object: &ObjectRef,
) -> anyhow::Result<()> {
    let view = editor.view();
    let id = editor.active_id().unwrap();
    let task = editor.prepare_save(id, &dir.path().join("explicit-grid"), false)?;
    let saved = editor.finish_save(&mut task.run())?;
    let mut sdk = crate::support::open_fixture(&saved.path)?;
    crate::support::publish_fixture(&mut sdk, "Explicit conversion density", |edit| {
        edit.edit_scene_content(
            zipzi_sdk::SceneContentEdit::ResizeWarp {
                transform_id: object.id.clone(),
                rows: 4,
                columns: 4,
                quad: true,
            },
            Default::default(),
            &Default::default(),
        )
        .map(|_| ())
        .map(|_| ())
    })?;
    crate::support::publish_fixture(&mut sdk, "Explicit controller density", |edit| {
        edit.edit_scene_content(
            zipzi_sdk::SceneContentEdit::WarpAuthoring {
                transform_id: object.id.clone(),
                settings: zipzi_core::WarpAuthoringSettings {
                    bezier_grid: Some(zipzi_core::WarpBezierGrid {
                        rows: 2,
                        columns: 2,
                    }),
                    ..Default::default()
                },
            },
            Default::default(),
            &Default::default(),
        )
        .map(|_| ())
        .map(|_| ())
    })?;
    crate::support::save_fixture(&mut sdk, &saved.path)?;
    *editor = crate::support::editor_from_document(Document::open(&saved.path)?);
    if let Some(binding) = editor
        .document()
        .unwrap()
        .skeletal_document()
        .binding_for_scene(&object.id)
    {
        editor.open_character_axis(editor.active_id().unwrap(), &binding.axes[0].parameter_id)?;
    }
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 2.,
    });
    editor.reset_view();
    editor.set_zoom_at(view.zoom, None);
    editor.pan_by(view.pan);
    editor.execute(EditorCommand::SelectObject(object.clone()))?;
    shown(editor)?;
    Ok(())
}
