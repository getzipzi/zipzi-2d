use gpui_kit::{AppContext as _, TestAppContext, point, px, test::TestWindowExt};
use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};

#[gpui_kit::test]
fn skinned_multi_mesh_drag_shares_one_candidate_per_move(cx: &mut TestAppContext) {
    use super::super::{
        canvas::common::present_canvas,
        document_fixture, setup_with_document,
        slide_number_input::{press, release, slide},
    };
    use zipzi_core::skeleton::{
        Bone, BoneInfluence, BoneLocal, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
    };

    let (mut doc, assets) = document_fixture::sample_document_with_parts().unwrap();
    let saved = doc.save(&assets.path().join("drag.zipzi")).unwrap();
    let mut session = document_fixture::open_fixture(&saved.path).unwrap();
    let model = doc.skeletal_document();
    let meshes: Vec<_> = model
        .mesh_order()
        .iter()
        .map(|id| model.mesh(id).unwrap())
        .collect();
    document_fixture::publish_fixture(&mut session, "Skin both meshes", |edit| {
        for mesh in &meshes {
            let bone = uuid::Uuid::new_v4().to_string();
            edit.create_bone(
                mesh.part_id.clone().into(),
                Bone {
                    id: bone.clone(),
                    name: mesh.name.clone(),
                    parent_id: None,
                    length: 10.,
                    inherit: Default::default(),
                    setup: BoneLocal {
                        scale_x: 2.,
                        ..Default::default()
                    },
                },
            )?;
            edit.set_mesh_skinning(
                &mesh.id,
                Some(MeshSkinning {
                    vertices: mesh
                        .vertex_ids
                        .iter()
                        .zip(&mesh.base_positions)
                        .map(|(&vertex_id, p)| MeshSkinVertex {
                            vertex_id,
                            influences: vec![MeshSkinInfluence {
                                id: 0,
                                bind: BoneInfluence {
                                    bone_id: bone.clone(),
                                    weight: 1.,
                                    local: zipzi_core::Vec2::new(p.x / 2., p.y),
                                },
                            }],
                        })
                        .collect(),
                }),
            )?;
        }
        Ok(())
    })
    .unwrap();
    document_fixture::save_fixture(&mut session, &saved.path).unwrap();
    let doc = zipzi_editor_core::Document::open(&saved.path).unwrap();
    let baseline = doc.skeletal_document();
    let h = setup_with_document(cx, doc, assets);
    present_canvas(&h, cx);
    h.view.update(cx, |view, cx| {
        view.editor.set_zoom_at(view.editor.view().zoom * 0.8, None);
        view.redraw(cx);
    });
    assert_eq!(meshes.len(), 2);
    for (count, cancel) in [(1, false), (meshes.len(), false), (meshes.len(), true)] {
        h.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::SelectObjects(
                    meshes[..count]
                        .iter()
                        .map(|m| ObjectRef::new(ObjectKind::Mesh, &m.id))
                        .collect(),
                ))
                .unwrap();
            view.redraw(cx);
        });
        present_canvas(&h, cx);
        let (origin, scale, history) = cx
            .update_window(h.window, |_, window, cx| {
                window.activate_window();
                window.render_frame(cx);
                let view = h.view.read(cx);
                let scale = view.modeling_frame().unwrap().canvas.transform.scale;
                let history = view.editor.document().unwrap().history_lengths();
                let icon = window
                    .find(("canvas-move-handle", 0usize))
                    .bounds()
                    .center();
                press(window, icon, cx);
                (icon, scale, history)
            })
            .unwrap();
        for dx in [8., 16.] {
            let work = cx
                .update_window(h.window, |_, window, cx| {
                    let capture = zipzi_core::benchmark::Capture::start();
                    slide(window, origin + point(px(dx), px(0.)), false, cx);
                    capture.finish()
                })
                .unwrap();
            present_canvas(&h, cx);
            h.view.read_with(cx, |view, _| {
                assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                let document = view.editor.document().unwrap();
                let candidate = document.skeletal_document();
                let canvas = &view.modeling_frame().unwrap().canvas;
                assert_eq!(document.history_lengths(), history);
                for (index, mesh) in meshes.iter().enumerate() {
                    let delta = if index < count { dx / scale } else { 0. };
                    let next = candidate.mesh(&mesh.id).unwrap();
                    let displayed = canvas.geometry.mesh(&mesh.id).unwrap();
                    let bind = next.skinning.as_ref().unwrap();
                    for (i, p) in mesh.base_positions.iter().enumerate() {
                        let expected_x = p.x + delta;
                        assert!(
                            (next.base_positions[i].x - expected_x).abs() < 0.002,
                            "Mesh {index}, vertex {i}, after dragging {count} meshes by {dx}px"
                        );
                        let local = bind.vertices[i].influences[0].bind.local;
                        assert!((local.x - expected_x / 2.).abs() < 0.002);
                        assert!((displayed.vertices[i].1.x - expected_x).abs() < 0.002);
                    }
                }
            });
            assert_eq!(work["core.freeze_candidate"].calls, 1, "{work:?}");
            assert!(
                work.get("core.validate_document")
                    .is_none_or(|m| m.calls <= 1),
                "{work:?}"
            );
        }
        cx.update_window(h.window, |_, window, cx| {
            if cancel {
                window.press("escape", cx);
            }
            release(window, origin + point(px(16.), px(0.)), cx);
        })
        .unwrap();
        h.view.update(cx, |view, _| {
            if !cancel {
                assert_eq!(
                    view.editor.document().unwrap().history_lengths().0,
                    history.0 + 1
                );
                view.editor.execute(EditorCommand::Undo).unwrap();
            }
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.history_lengths().0, history.0);
            for mesh in &meshes {
                assert_eq!(
                    doc.skeletal_document().mesh(&mesh.id),
                    baseline.mesh(&mesh.id)
                );
            }
        });
    }
}
