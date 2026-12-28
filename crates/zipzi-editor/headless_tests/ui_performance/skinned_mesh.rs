use gpui_kit::{TestAppContext, point, px, test::TestWindowExt};
use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};

#[gpui_kit::test]
fn skinned_multi_mesh_drag_shares_one_candidate_per_move(cx: &mut TestAppContext) {
    check_skinned_drag(false, cx);
}

#[gpui_kit::test]
fn post_skin_warp_drag_updates_local_and_displayed_positions(cx: &mut TestAppContext) {
    check_skinned_drag(true, cx);
}

fn check_skinned_drag(warp: bool, cx: &mut TestAppContext) {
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
                Some(mesh.part_id.clone().into()),
                Bone {
                    id: bone.clone(),
                    name: mesh.name.clone(),
                    parent_id: None,
                    length: 10.,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: BoneLocal {
                        scale_x: 2.,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )?;
            if warp {
                use zipzi_core::{SpaceParentId, Transform, Vec2, WarpTransform};
                let parent = uuid::Uuid::new_v4().to_string();
                document_fixture::insert_transform(
                    edit,
                    Transform {
                        id: parent.clone(),
                        part_id: Some(mesh.part_id.clone().into()),
                        warp: WarpTransform {
                            rows: 1,
                            columns: 1,
                            quad: true,
                            bezier: None,
                            points: vec![
                                Vec2::new(0., 0.),
                                Vec2::new(256., 0.),
                                Vec2::new(0., 256.),
                                Vec2::new(256., 256.),
                            ],
                        },
                        ..Default::default()
                    },
                )?;
                let mut child = (*mesh).clone();
                child.parent_id = SpaceParentId::warp(parent);
                for p in &mut child.base_positions {
                    p.x /= 256.;
                    p.y /= 256.;
                }
                edit.replace_mesh(child)?;
                edit.bind_meshes(
                    vec![mesh.id.clone()],
                    zipzi_contract::kernel_commands::MeshBindTarget::Weighted { bones: vec![bone] },
                    Default::default(),
                    Default::default(),
                    &Default::default(),
                )?;
                continue;
            }
            edit.set_mesh_skinning(
                &mesh.id,
                Some(MeshSkinning {
                    reference: None,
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
        let (origin, scale, history) = h.in_window(cx, |window, cx| {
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
        });
        for dx in [8., 16.] {
            let work = h.in_window(cx, |window, cx| {
                let capture = zipzi_core::benchmark::Capture::start();
                slide(window, origin + point(px(dx), px(0.)), false, cx);
                capture.finish()
            });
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
                            (next.base_positions[i].x * if warp { 256. } else { 1. } - expected_x)
                                .abs()
                                < 0.002,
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
        h.in_window(cx, |window, cx| {
            if cancel {
                window.press("escape", cx);
            }
            release(window, origin + point(px(16.), px(0.)), cx);
        });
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

#[gpui_kit::test]
fn parameter_canvas_mesh_key_and_drag_at_interpolated_input(cx: &mut TestAppContext) {
    check_parameter_mesh_drag(true, false, cx);
}

#[gpui_kit::test]
fn parameter_canvas_first_mesh_drag_stays_visible_off_key(cx: &mut TestAppContext) {
    check_parameter_mesh_drag(false, false, cx);
}

#[gpui_kit::test]
fn setup_baseform_mesh_drag(cx: &mut TestAppContext) {
    check_parameter_mesh_drag(true, true, cx);
}

fn check_parameter_mesh_drag(bound: bool, setup: bool, cx: &mut TestAppContext) {
    use super::super::{
        canvas::common::present_canvas,
        document_fixture, setup_with_document,
        slide_number_input::{press, release, slide},
    };
    let (doc, assets) = document_fixture::sample_document_with_bound_and_unbound_layers().unwrap();
    let axis = doc.parameters()[0].id.clone();
    let baseline = doc.skeletal_document();
    let id = baseline
        .mesh_order()
        .iter()
        .find(|id| baseline.binding_for_mesh(id).is_some() == bound)
        .unwrap();
    let object = ObjectRef::new(ObjectKind::Mesh, id);
    let h = setup_with_document(cx, doc, assets);
    h.view.update(cx, |v, cx| {
        let doc = v.editor.active_id().unwrap();
        if setup {
            v.editor.enter_setup(doc).unwrap();
        } else {
            v.editor.open_character_axis(doc, &axis).unwrap();
        }
        v.editor
            .inspect_authoring_object(doc, object.clone())
            .unwrap();
        if !setup {
            v.editor.locate_function_input(doc, 0.5).unwrap();
        }
        v.redraw(cx);
    });
    present_canvas(&h, cx);
    let origin = h.in_window(cx, |w, cx| {
        w.activate_window();
        w.render_frame(cx);
        let p = h.editor(cx).overlay().vertices[0].position;
        w.find("canvas-body").bounds().origin + point(px(p.x), px(p.y))
    });
    let grid = |v: &crate::EditorView| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .binding_for_mesh(id)
            .cloned()
    };
    let target = |dx| origin + point(px(dx), px(0.));
    for cancel in [true, false] {
        h.in_window(cx, |w, cx| {
            press(w, origin, cx);
            assert_eq!(
                grid(h.view.read(cx)).as_ref(),
                baseline.binding_for_mesh(id)
            );
            if setup {
                assert_eq!(
                    h.document(cx).skeletal_document().mesh(id),
                    baseline.mesh(id)
                );
            }
        });
        for dx in [8., 16., 24.] {
            let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
            let seen = notifications.clone();
            let observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
            let work = h.in_window(cx, |w, cx| {
                let capture = zipzi_core::benchmark::Capture::start();
                slide(w, target(dx), false, cx);
                capture.finish()
            });
            cx.run_until_parked();
            drop(observe);
            if dx > 8. {
                assert_eq!(
                    notifications.get(),
                    0,
                    "Continuous mesh move notified EditorView"
                );
                assert_eq!(work["core.freeze_candidate"].calls, 1, "{work:?}");
            }
            present_canvas(&h, cx);
            h.view.read_with(cx, |v, _| {
                assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
                let binding = grid(v).unwrap();

                let frame = &v.modeling_frame().unwrap().canvas;
                let x = baseline.mesh(id).unwrap().base_positions[0].x + dx / frame.transform.scale;
                if setup {
                    assert_eq!(&binding, baseline.binding_for_mesh(id).unwrap());
                    let candidate = v.editor.document().unwrap().skeletal_document();
                    assert!((candidate.mesh(id).unwrap().base_positions[0].x - x).abs() < 0.001);
                } else {
                    assert_eq!(binding.axes[0].keys, vec![0., 0.5, 1.]);
                    assert!((binding.columns.positions(1).unwrap()[0].x - x).abs() < 0.001);
                }
                assert!((frame.geometry.mesh(id).unwrap().vertices[0].1.x - x).abs() < 0.001);
                assert!(
                    (v.editor.overlay().vertices[0].position.x
                        - frame
                            .transform
                            .to_viewport(frame.geometry.mesh(id).unwrap().vertices[0].1)
                            .x)
                        .abs()
                        < 0.001
                );
                assert_eq!(v.editor.document().unwrap().history_lengths().0, 0);
            });
        }
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, target(24.), cx);
            w.render_frame(cx);
            assert_eq!(h.document(cx).history_lengths().0, usize::from(!cancel));
            if !cancel {
                h.view.update(cx, |v, cx| {
                    let doc = v.editor.active_id().unwrap();
                    if !setup {
                        for value in [0., 0.499, 0.501, 1.] {
                            v.editor.locate_function_input(doc, value).unwrap();
                            let frame = v.editor.preview().unwrap().scene.viewport_frame;
                            let mesh = frame.drawables.iter().find(|d| d.id == *id).unwrap();
                            assert!(
                                mesh.visible && mesh.enabled && mesh.opacity > 0.,
                                "hidden at {value}"
                            );
                        }
                        v.editor.locate_function_input(doc, 0.5).unwrap();
                    }
                    v.editor.execute(EditorCommand::Undo).unwrap();
                    v.redraw(cx);
                });
            }
            assert_eq!(
                grid(h.view.read(cx)).as_ref(),
                baseline.binding_for_mesh(id)
            );
        });
        present_canvas(&h, cx);
    }
    h.in_window(cx, |w, cx| {
        press(w, origin, cx);
        slide(w, target(8.), false, cx);
        slide(w, origin, false, cx);
        release(w, origin, cx);
        w.render_frame(cx);
        assert_eq!(
            grid(h.view.read(cx)).as_ref(),
            baseline.binding_for_mesh(id)
        );
        assert_eq!(h.document(cx).history_lengths().0, 0);
        if setup {
            assert_eq!(
                h.document(cx).skeletal_document().mesh(id),
                baseline.mesh(id)
            );
            return;
        }
        use crate::headless_tests::shortcuts::{ignored_key_presses, set_keys};
        use zipzi_editor_core::CommandId::ViewportKeySelection;
        set_keys(cx, ViewportKeySelection, &[]);
        w.press("k", cx);
        set_keys(cx, ViewportKeySelection, &["alt-k"]);
        w.press("k", cx);
        ignored_key_presses(w, cx, "alt-k");
        assert_eq!(h.document(cx).history_lengths().0, 0);
        w.press("alt-k", cx);
        w.render_frame(cx);
        assert_eq!(
            grid(h.view.read(cx)).unwrap().axes[0].keys,
            vec![0., 0.5, 1.]
        );
        w.press("alt-k", cx);
        assert_eq!(h.document(cx).history_lengths().0, 1);
        assert_eq!(
            h.document(cx).skeletal_document().mesh(id),
            baseline.mesh(id)
        );
    });
}
