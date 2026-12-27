mod binding;

use super::super::{
    canvas::common::present_canvas,
    document_fixture, setup_with_document,
    slide_number_input::{press, press_with_modifiers, release, slide},
};
use gpui_kit::{
    App, InputEvent as _, Modifiers, ModifiersChangedEvent, MouseButton, MouseMoveEvent, Pixels,
    Point, TestAppContext, Window, point, px, test::TestWindowExt,
};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::skeleton::{
    Bone, BoneInfluence, BoneLocal, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
};
use zipzi_editor_core::{
    CanvasSelectionOperation as Operation, EditorCommand, ObjectKind, ObjectRef,
};

fn hover(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    window.dispatch_event(
        MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Default::default(),
        }
        .to_platform_input(),
        cx,
    );
}

fn option(window: &mut Window, held: bool, cx: &mut App) {
    window.dispatch_event(
        ModifiersChangedEvent {
            modifiers: Modifiers {
                alt: held,
                ..Default::default()
            },
            capslock: Default::default(),
        }
        .to_platform_input(),
        cx,
    );
}

type WeightScene = (
    super::super::Harness,
    zipzi_core::Mesh,
    std::path::PathBuf,
    [String; 5],
);

fn enter_with_mesh(rigid: bool, cx: &mut TestAppContext) -> WeightScene {
    enter_weight_tool(rigid, true, cx)
}

fn enter_weight_tool(rigid: bool, preselect: bool, cx: &mut TestAppContext) -> WeightScene {
    let (mut doc, assets) = document_fixture::sample_document_with_parts().unwrap();
    let path = doc.save(&assets.path().join("weights.zipzi")).unwrap().path;
    let state = doc.skeletal_document();
    let mesh = state.mesh(&state.mesh_order()[0]).unwrap().clone();
    let other_mesh = state.mesh(&state.mesh_order()[1]).unwrap();
    let mut session = document_fixture::open_fixture(&path).unwrap();
    let bones = std::array::from_fn(|_| uuid::Uuid::new_v4().to_string());
    document_fixture::publish_fixture(&mut session, "Bind sleeve", |c| {
        for (i, id) in bones.iter().enumerate() {
            let part = if i == 4 {
                &other_mesh.part_id
            } else {
                &mesh.part_id
            };
            c.create_bone(
                Some(part.clone().into()),
                Bone {
                    id: id.clone(),
                    name: id.clone(),
                    parent_id: None,
                    length: 10.,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: if i == 2 {
                        BoneLocal {
                            x: 128.,
                            y: 128.,
                            ..Default::default()
                        }
                    } else {
                        BoneLocal::default()
                    },
                    ..Default::default()
                },
            )?;
        }
        document_fixture::organize_mesh(c, &other_mesh.id, &mesh.part_id)?;
        c.set_mesh_skinning(
            &other_mesh.id,
            Some(MeshSkinning {
                reference: None,
                vertices: other_mesh
                    .vertex_ids
                    .iter()
                    .zip(&other_mesh.base_positions)
                    .map(|(&vertex_id, &local)| MeshSkinVertex {
                        vertex_id,
                        influences: [1, 3]
                            .map(|i| MeshSkinInfluence {
                                id: i as u32,
                                bind: BoneInfluence {
                                    bone_id: bones[i].clone(),
                                    weight: 0.5,
                                    local,
                                },
                            })
                            .into(),
                    })
                    .collect(),
            }),
        )?;
        if rigid {
            let mut rigid_mesh = mesh.clone();
            rigid_mesh.parent_id = Some(zipzi_core::SpaceParentId::Bone(bones[2].clone()));
            c.replace_mesh(rigid_mesh)?;
            let id = || uuid::Uuid::new_v4().to_string();
            let slot = id();
            let skin = id();
            let placeholder = id();
            use zipzi_sdk::RigEdit;
            c.edit_rig(RigEdit::single_slot(
                slot.clone(),
                bones[2].clone(),
                "Sleeve".into(),
                placeholder.clone(),
            ))?;
            c.edit_rig(RigEdit::CreateSkin {
                id: skin.clone(),
                name: "Sleeve".into(),
            })?;
            c.edit_rig(RigEdit::SetDefaultSkin {
                skin: Some(skin.clone()),
            })?;
            return c.edit_rig(RigEdit::SetSkinMapping {
                skin,
                slot,
                placeholder,
                target: Some(zipzi_sdk::SkinMappingTarget::Mesh(mesh.id.clone())),
                enable_mesh: false,
            });
        }
        c.set_mesh_skinning(
            &mesh.id,
            Some(MeshSkinning {
                reference: None,
                vertices: mesh
                    .vertex_ids
                    .iter()
                    .zip(&mesh.base_positions)
                    .map(|(&vertex_id, p)| MeshSkinVertex {
                        vertex_id,
                        influences: bones
                            .iter()
                            .take(3)
                            .enumerate()
                            .map(|(i, b)| MeshSkinInfluence {
                                id: i as u32,
                                bind: BoneInfluence {
                                    bone_id: b.clone(),
                                    weight: if i == 2 { 0. } else { 0.5 },
                                    local: if i == 2 {
                                        zipzi_core::Vec2::new(p.x - 128., p.y - 128.)
                                    } else {
                                        zipzi_core::Vec2::new(p.x + 10. * i as f32, p.y)
                                    },
                                },
                            })
                            .collect(),
                    })
                    .collect(),
            }),
        )
    })
    .unwrap();
    document_fixture::save_fixture(&mut session, &path).unwrap();
    let mut doc = zipzi_editor_core::Document::open(&path).unwrap();
    if preselect {
        doc.navigate(ObjectRef::new(ObjectKind::Mesh, &mesh.id))
            .unwrap();
    } else {
        doc.select_objects(Vec::new()).unwrap();
    }
    let h = setup_with_document(cx, doc, assets);
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        if preselect {
            assert!(!h.editor(cx).overlay().warp_frame_lines.is_empty());
        } else {
            assert!(h.document(cx).context().selections.is_empty());
        }
        w.click("tool_bone_weights", cx);
    });
    cx.run_until_parked();
    present_canvas(&h, cx);
    (h, mesh, path, bones)
}

#[gpui_kit::test]
fn weight_tool_can_pick_its_first_mesh_on_the_canvas(cx: &mut TestAppContext) {
    let (h, mesh, ..) = enter_weight_tool(false, false, cx);
    h.in_window(cx, |w, cx| {
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.active_tool(), zipzi_editor_core::ToolId::BoneWeights);
        assert!(editor.weight_edit_target().is_none());
        assert!(editor.overlay().weight_pies.is_empty());
        assert!(w.find("weight-select-mesh").visible());
        assert!(w.try_find("weight-bind").is_none());
        assert!(w.try_find("weight-direct").is_none());
        let origin = w.find("canvas-body").bounds().origin;
        let transform = h.view.read(cx).modeling_frame().unwrap().canvas.transform;
        let position = |x, y| {
            let p = transform.to_viewport(zipzi_editor_core::ModelPoint { x, y });
            origin + point(px(p.x), px(p.y))
        };
        let blank = position(-25., 60.);
        press(w, blank, cx);
        release(w, blank, cx);
        let at = position(197., 166.);
        let drag = at + point(px(12.), px(0.));
        press(w, at, cx);
        slide(w, drag, false, cx);
        release(w, drag, cx);
        assert!(h.editor(cx).weight_edit_target().is_none());
        hover(w, at, cx);
        assert!(!h.editor(cx).overlay().hover_lines.is_empty());
        press(w, at, cx);
        assert!(h.editor(cx).weight_edit_target().is_none());
        release(w, at, cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.active_tool(), zipzi_editor_core::ToolId::BoneWeights);
        assert_eq!(editor.weight_edit_target().unwrap().0, mesh.id);
        assert_eq!(editor.overlay().weight_pies.len(), mesh.vertex_ids.len());
        assert!(editor.canvas_components().is_empty());
        assert!(w.try_find("weight-select-mesh").is_none());
        assert!(w.find("weight-direct").visible());
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn weight_tool_can_pick_a_rigid_mesh_from_the_tree_after_entry(cx: &mut TestAppContext) {
    let (h, mesh, ..) = enter_weight_tool(true, false, cx);
    h.in_window(cx, |w, cx| {
        assert!(w.find("weight-select-mesh").visible());
        w.click(format!("parts-item-Mesh:{}", mesh.id), cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.active_tool(), zipzi_editor_core::ToolId::BoneWeights);
        assert_eq!(editor.weight_edit_target().unwrap().0, mesh.id);
        assert!(w.try_find("weight-select-mesh").is_none());
        assert!(w.find("weight-bind").visible());
        assert!(w.try_find("weight-direct").is_none());
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn weight_toolbar_orders_paint_controls_before_binding_actions(cx: &mut TestAppContext) {
    let (h, ..) = enter_with_mesh(false, cx);
    h.in_window(cx, |w, cx| {
        assert!(w.try_find("bone-weight-size").is_none());
        w.click("weight-add", cx);
        w.render_frame(cx);
        for pair in [
            "weight-bone",
            "weight-direct",
            "weight-add",
            "weight-remove",
            "weight-replace",
            "bone-weight-size",
            "bone-weight-strength",
            "brush-selection-more-button",
            "weight-bind",
            "weight-auto",
            "weight-update",
        ]
        .windows(2)
        {
            let first = w.find(pair[0]).bounds();
            let next = w.find(pair[1]).bounds();
            assert!(
                first.bottom() <= next.top()
                    || ((first.center().y - next.center().y).abs() <= px(1.)
                        && first.right() <= next.left()),
                "{pair:?} out of order: {first:?}, {next:?}"
            );
        }
    });
}

#[gpui_kit::test]
fn weight_cleanup_and_island_bone_picker_use_the_vertex_selection(cx: &mut TestAppContext) {
    let (h, mesh, _, bones) = enter_with_mesh(false, cx);
    let skin = |cx: &TestAppContext| {
        h.view.read_with(cx, |view, _| {
            view.editor
                .document()
                .unwrap()
                .skeletal_document()
                .mesh(&mesh.id)
                .unwrap()
                .skinning
                .clone()
                .unwrap()
        })
    };
    let before = skin(cx);
    let selected = h.in_window(cx, |w, cx| {
        w.click("weight-bind-islands", cx);
        assert!(h.editor(cx).weight_binding_count().is_none());
        assert!(h.view.read(cx).feedback.error.is_none());
        let overlay = h.editor(cx).overlay();
        let (index, pie) = overlay
            .weight_pies
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.position.y.total_cmp(&b.position.y))
            .unwrap();
        let at =
            w.find("canvas-body").bounds().origin + point(px(pie.position.x), px(pie.position.y));
        press(w, at, cx);
        release(w, at, cx);
        index
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.click("weight-clean", cx);
        w.render_frame(cx);
        w.within("popup-menu").click(0, cx);
    });
    let clean = skin(cx);
    for (i, vertex) in clean.vertices.iter().enumerate() {
        if i == selected {
            assert_eq!(vertex.influences.len(), 2);
        } else {
            assert_eq!(vertex, &before.vertices[i]);
        }
    }
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.click("weight-bind-islands", cx);
        h.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        w.click(format!("bone-item-Skeletal(Bone):{}", bones[1]), cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(1));
        w.click("weight-bind", cx);
    });
    for vertex in &skin(cx).vertices {
        let weights: Vec<_> = vertex
            .influences
            .iter()
            .filter(|i| i.bind.weight > 0.)
            .map(|i| (&i.bind.bone_id, i.bind.weight))
            .collect();
        assert_eq!(weights, vec![(&bones[1], 1.)]);
    }
    h.view.update(cx, |view, _| {
        view.editor.execute(EditorCommand::Undo).unwrap()
    });
    assert_eq!(skin(cx), clean);
    h.view.update(cx, |view, _| {
        view.editor.execute(EditorCommand::Undo).unwrap()
    });
    assert_eq!(skin(cx), before);
}

#[gpui_kit::test]
fn weight_bone_menu_and_canvas_follow_the_mesh_binding(cx: &mut TestAppContext) {
    let (h, mesh, _, bones) = enter_with_mesh(false, cx);
    let other = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .mesh_order()[1]
            .clone()
    });
    let check_and_pick = |expected: &[usize], index: usize, cx: &mut TestAppContext| {
        h.in_window(cx, |w, cx| {
            let editor = &h.view.read(cx).editor;
            let controls = editor.bone_weight_controls().unwrap();
            let overlay = editor.overlay();
            assert!(overlay.editing_bone_weights);
            let mut visible: Vec<_> = overlay
                .bones
                .iter()
                .map(|b| b.color.unwrap() >> 8)
                .collect();
            let mut expected_colors: Vec<_> = expected
                .iter()
                .map(|&i| controls.colors[&bones[i]])
                .collect();
            visible.sort_unstable();
            expected_colors.sort_unstable();
            assert_eq!(visible, expected_colors);
            w.click("weight-bone", cx);
            w.render_frame(cx);
            let mut menu = w.within("popup-menu");
            for (row, &i) in expected.iter().enumerate() {
                assert_eq!(menu.find(row).label(), Some(bones[i].as_str()));
            }
            assert!(menu.try_find(expected.len()).is_none());
            menu.click(index, cx);
            assert_eq!(
                h.editor(cx).bone_weight_controls().unwrap().active,
                bones[expected[index]]
            );
        });
    };
    check_and_pick(&[0, 1, 2], 2, cx);
    let shared_color = h.view.read_with(cx, |v, _| {
        v.editor.bone_weight_controls().unwrap().colors[&bones[1]]
    });
    h.view.update(cx, |v, _| {
        let editor = &mut v.editor;
        assert!(
            editor
                .execute(EditorCommand::SetWeightBone(bones[3].clone()))
                .is_err()
        );
        editor
            .execute(EditorCommand::SelectCanvasObjects(vec![ObjectRef::new(
                ObjectKind::Mesh,
                &other,
            )]))
            .unwrap();
        let controls = editor.bone_weight_controls().unwrap();
        assert_eq!(controls.active, bones[1]);
        assert_eq!(controls.colors[&bones[1]], shared_color);
    });
    present_canvas(&h, cx);
    check_and_pick(&[1, 3], 1, cx);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        w.click(format!("bone-item-Skeletal(Bone):{}", bones[0]), cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.bone_weight_controls().unwrap().active, bones[0]);
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    });
    check_and_pick(&[0, 1, 3], 1, cx);
    check_and_pick(&[1, 3], 1, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("bone-item-Skeletal(Bone):{}", bones[0]), cx);
        w.click("weight-add", cx);
        let p = h.editor(cx).overlay().weight_pies[0].position;
        let at = w.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
        press(w, at, cx);
        release(w, at, cx);
        let editor = &h.view.read(cx).editor;
        let model = editor.document().unwrap().skeletal_document();
        assert!(
            model
                .mesh(&other)
                .unwrap()
                .skinning
                .as_ref()
                .unwrap()
                .references_bone(&bones[0])
        );
        assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    });
    present_canvas(&h, cx);
    check_and_pick(&[0, 1, 3], 0, cx);
    h.view
        .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
    present_canvas(&h, cx);
    check_and_pick(&[1, 3], 1, cx);
    h.view.update(cx, |v, _| {
        v.editor
            .execute(EditorCommand::SelectObjects(vec![ObjectRef::new(
                ObjectKind::Mesh,
                &mesh.id,
            )]))
            .unwrap();
    });
    present_canvas(&h, cx);
    check_and_pick(&[0, 1, 2], 0, cx);
}

#[gpui_kit::test]
fn weight_mesh_click_switches_only_on_release_and_keeps_shared_bone(cx: &mut TestAppContext) {
    let (h, mesh, _, bones) = enter_with_mesh(false, cx);
    let other = h.view.update(cx, |v, _| {
        v.editor
            .execute(EditorCommand::SetWeightBone(bones[1].clone()))
            .unwrap();
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .mesh_order()[1]
            .clone()
    });
    h.in_window(cx, |w, cx| {
        let origin = w.find("canvas-body").bounds().origin;
        let frame = &h.view.read(cx).modeling_frame().unwrap().canvas;
        let position = |x, y| {
            let p = frame
                .transform
                .to_viewport(zipzi_editor_core::ModelPoint { x, y });
            origin + point(px(p.x), px(p.y))
        };
        // The posed left vertex is at x=29. The second diamond begins at x=24.
        let vertex = position(29., 128.);
        let at = position(26., 128.);
        let back = position(197., 166.);
        press(w, vertex, cx);
        release(w, vertex, cx);
        assert_eq!(h.editor(cx).canvas_components().len(), 1);
        w.click("weight-add", cx);
        w.render_frame(cx);
        hover(w, at, cx);
        let overlay = h.editor(cx).overlay();
        assert_eq!(
            overlay.feedback.hovered_object_label.as_deref(),
            Some("Second")
        );
        assert!(!overlay.hover_lines.is_empty());
        let slight = at + point(px(2.), px(0.));
        for cancel in [true, false] {
            press(w, at, cx);
            slide(w, slight, false, cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(editor.weight_edit_target().unwrap().0, mesh.id);
            assert!(!editor.document().unwrap().has_pending_edit());
            if cancel {
                w.press("escape", cx);
            }
            release(w, slight, cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(
                editor.weight_edit_target().unwrap().0,
                if cancel { &mesh.id } else { &other }
            );
            assert_eq!(editor.canvas_components().len(), usize::from(cancel));
            assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        }
        w.render_frame(cx);
        let controls = h.editor(cx).bone_weight_controls().unwrap();
        assert_eq!(controls.active, bones[1]);
        assert_eq!(controls.mode, zipzi_editor_core::BoneWeightMode::Add);
        assert_eq!(controls.bones.len(), 2);
        assert_eq!(w.find("weight-add").checked(), Some(true));
        w.click("weight-direct", cx);
        w.render_frame(cx);
        press(w, back, cx);
        release(w, back, cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.weight_edit_target().unwrap().0, mesh.id);
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn weight_marquee_previews_pies_until_release_or_escape(cx: &mut TestAppContext) {
    let (h, ..) = enter_with_mesh(false, cx);
    h.in_window(cx, |w, cx| {
        let origin = w.find("canvas-body").bounds().origin;
        let transform = h.view.read(cx).modeling_frame().unwrap().canvas.transform;
        let position = |x, y| {
            let p = transform.to_viewport(zipzi_editor_core::ModelPoint { x, y });
            origin + point(px(p.x), px(p.y))
        };
        let check = |w: &mut Window, cx: &mut App, previewing, shown: usize, committed| {
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            let controls = editor.bone_weight_controls().unwrap();
            assert_eq!(controls.selected, shown);
            let overlay = editor.overlay();
            assert_eq!(overlay.marquee.is_some(), previewing);
            assert_eq!(
                overlay.weight_pies.iter().filter(|p| p.selected).count(),
                shown
            );
            assert_eq!(editor.canvas_components().len(), committed);
            assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
            assert!(w.try_find("weight-vertex-count").is_none());
        };
        let start = position(22., 135.);
        let left = position(64., 90.);
        let both = position(145., 12.);
        check(w, cx, false, 0, 0);
        press(w, start, cx);
        slide(w, left, false, cx);
        check(w, cx, true, 1, 0);
        for (end, shown) in [(both, 2), (left, 1)] {
            let trace = zipzi_core::benchmark::Capture::start();
            slide(w, end, false, cx);
            let work = trace.finish();
            assert!(work.get("editor.object_index_build").is_none(), "{work:?}");
            assert!(work.get("core.freeze_candidate").is_none(), "{work:?}");
            check(w, cx, true, shown, 0);
        }
        release(w, left, cx);
        check(w, cx, false, 1, 1);

        press(w, start, cx);
        let empty = position(60., 142.);
        slide(w, empty, false, cx);
        check(w, cx, true, 0, 1);
        w.press("escape", cx);
        release(w, empty, cx);
        check(w, cx, false, 1, 1);

        let primary = Modifiers {
            platform: cfg!(target_os = "macos"),
            control: !cfg!(target_os = "macos"),
            ..Default::default()
        };
        // Add the bottom vertex, then expand over the original one without double counting.
        press_with_modifiers(w, both, primary, cx);
        slide(w, position(110., 38.), false, cx);
        check(w, cx, true, 2, 1);
        slide(w, start, false, cx);
        check(w, cx, true, 2, 1);
        release(w, start, cx);
        check(w, cx, false, 2, 2);
    });
    // The selected neighbors are closer than the ring diameter at the first zoom.
    for zoom in [0.1, 0.15] {
        h.view.update(cx, |v, _| {
            let binding = v.editor.primary_viewport_binding().unwrap();
            v.editor.set_viewport_zoom(binding, zoom, None).unwrap();
        });
        present_canvas(&h, cx);
        h.view.read_with(cx, |view, _| {
            use zipzi_editor_render::canvas_overlay::{
                CanvasDrawList, CanvasOptions, CanvasPalette, PrimitiveKind,
            };
            let overlay = view.editor.overlay();
            assert_eq!(overlay.weight_pies.len(), 4);
            assert_eq!(overlay.weight_pies.iter().filter(|p| p.selected).count(), 2);
            let metrics = view.modeling_frame().unwrap().canvas.transform.metrics;
            let list = CanvasDrawList::new(
                &overlay,
                [metrics.width, metrics.height],
                CanvasPalette::new(true),
                CanvasOptions::default(),
            )
            .unwrap();
            for pie in overlay.weight_pies.iter().filter(|p| p.selected) {
                assert!(
                    list.primitives.iter().any(|marker| {
                        marker.kind() == PrimitiveKind::Marker
                            && marker.geometry == [pie.position.x, pie.position.y, 9., 9.]
                    }),
                    "missing full-size ring at zoom {zoom}"
                );
            }
        });
    }
}

#[gpui_kit::test]
fn weight_mesh_direct_marquee_and_overlap_use_the_press_target(cx: &mut TestAppContext) {
    let (h, mesh, ..) = enter_with_mesh(false, cx);
    h.in_window(cx, |w, cx| {
        let origin = w.find("canvas-body").bounds().origin;
        let frame = &h.view.read(cx).modeling_frame().unwrap().canvas;
        let transform = frame.transform;
        let position = |x, y| {
            let p = transform.to_viewport(zipzi_editor_core::ModelPoint { x, y });
            origin + point(px(p.x), px(p.y))
        };
        let hits = frame
            .geometry
            .mesh_hits(zipzi_editor_core::ModelPoint { x: 90., y: 117. });
        assert_eq!(hits.len(), 2);
        // Start on the second diamond and drag across the first one's left vertex.
        let start = position(64., 90.);
        let end = position(22., 135.);
        press(w, start, cx);
        slide(w, end, false, cx);
        assert!(h.editor(cx).overlay().marquee.is_some());
        release(w, end, cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.weight_edit_target().unwrap().0, mesh.id);
        assert_eq!(editor.canvas_components().len(), 1);
        assert_eq!(editor.canvas_components()[0].object.id, mesh.id);
        // With the back mesh active, a plain click in the overlap picks the front one.
        h.view.update(cx, |v, _| {
            v.editor
                .execute(EditorCommand::SelectCanvasObjects(vec![ObjectRef::new(
                    ObjectKind::Mesh,
                    &hits[1],
                )]))
                .unwrap();
        });
        let overlap = position(90., 117.);
        press(w, overlap, cx);
        release(w, overlap, cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.weight_edit_target().unwrap().0, hits[0]);
        assert!(editor.canvas_components().is_empty());
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn weight_mesh_switches_to_and_from_rigid_but_never_during_binding(cx: &mut TestAppContext) {
    let (h, mesh, _, bones) = enter_with_mesh(true, cx);
    h.in_window(cx, |w, cx| {
        let origin = w.find("canvas-body").bounds().origin;
        let transform = h.view.read(cx).modeling_frame().unwrap().canvas.transform;
        let position = |x, y| {
            let p = transform.to_viewport(zipzi_editor_core::ModelPoint { x, y });
            origin + point(px(p.x), px(p.y))
        };
        let bound = position(100., 120.);
        let rigid = position(200., 222.);
        let candidates = |cx: &App, x, y| {
            let view = h.view.read(cx);
            let frame = &view.modeling_frame().unwrap().canvas;
            let p = frame
                .transform
                .to_viewport(zipzi_editor_core::ModelPoint { x, y });
            view.editor.pick_candidates(p, Some(frame.version))
        };
        assert!(h.editor(cx).bone_weight_controls().is_none());
        press(w, bound, cx);
        release(w, bound, cx);
        w.render_frame(cx);
        assert!(h.editor(cx).bone_weight_controls().is_some());
        assert!(w.try_find("weight-bone").is_some());
        press(w, rigid, cx);
        release(w, rigid, cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_edit_target().unwrap().0, mesh.id);
        assert!(w.try_find("weight-bone").is_none());
        hover(w, bound, cx);
        assert!(!h.editor(cx).overlay().hover_lines.is_empty());
        w.click("weight-bind", cx);
        w.render_frame(cx);
        assert!(candidates(cx, 100., 120.).is_empty());
        let other = h.document(cx).skeletal_document().mesh_order()[1].clone();
        w.click(format!("parts-item-Mesh:{other}"), cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(1));
        for at in [rigid, bound] {
            hover(w, at, cx);
            let overlay = h.editor(cx).overlay();
            assert!(overlay.hover_lines.is_empty());
            assert!(overlay.feedback.hovered_object_label.is_none());
            assert!(overlay.bones.iter().all(|b| !b.hovered));
        }
        press(w, bound, cx);
        release(w, bound, cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.weight_binding_count(), Some(1));
        let doc = editor.document().unwrap();
        assert_eq!(doc.context().selection.as_ref().unwrap().id, mesh.id);
        assert_eq!(doc.history_lengths(), (0, 0));

        // The parent joint sits on the other mesh. Only the bone can be toggled.
        let joint = position(128., 128.);
        hover(w, joint, cx);
        let overlay = h.editor(cx).overlay();
        assert!(overlay.hover_lines.is_empty());
        assert_eq!(
            overlay.feedback.hovered_object_label.as_ref(),
            Some(&bones[2])
        );
        assert_eq!(overlay.bones.iter().filter(|b| b.hovered).count(), 1);
        let hits = candidates(cx, 128., 128.);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].object, ObjectRef::new(ObjectKind::Bone, &bones[2]));
        press(w, joint, cx);
        release(w, joint, cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(0));
        w.press("escape", cx);
        w.render_frame(cx);
        hover(w, bound, cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.weight_binding_count(), None);
        assert!(!editor.overlay().hover_lines.is_empty());
        assert!(
            candidates(cx, 100., 120.)
                .iter()
                .any(|hit| hit.object.kind == ObjectKind::Mesh)
        );
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn weight_mesh_drag_from_other_mesh_paints_original_from_press_and_undoes(cx: &mut TestAppContext) {
    let (h, mesh, ..) = enter_with_mesh(false, cx);
    let skins = |cx: &App| {
        let doc = h.document(cx).skeletal_document();
        [0, 1].map(|i| {
            doc.mesh(&doc.mesh_order()[i])
                .unwrap()
                .skinning
                .clone()
                .unwrap()
        })
    };
    h.in_window(cx, |w, cx| {
        w.click("weight-add", cx);
        w.render_frame(cx);
        let frame = &h.view.read(cx).modeling_frame().unwrap().canvas;
        let p = frame
            .transform
            .to_viewport(zipzi_editor_core::ModelPoint { x: 26., y: 128. });
        let scale = frame.transform.scale;
        let at = w.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
        let before = skins(cx);
        h.view.update(cx, |v, _| {
            let mut brush = v.editor.bone_brush_settings();
            // Put the vertex just inside the brush at press and outside at the first drag.
            brush.diameter = 2. * (3. * scale + 1.);
            brush.hardness = 1.;
            v.editor
                .execute(EditorCommand::SetBoneBrushSettings(brush))
                .unwrap();
        });
        press(w, at, cx);
        slide(w, at - point(px(2.), px(0.)), false, cx);
        assert_eq!(skins(cx), before);
        slide(w, at - point(px(3.), px(0.)), false, cx);
        let painted = skins(cx);
        assert_ne!(painted[0], before[0]);
        assert_eq!(painted[1], before[1]);
        assert!(h.document(cx).has_pending_edit());
        // Returning to the press must never turn a stroke into a click.
        slide(w, at, false, cx);
        release(w, at, cx);
        assert_eq!(h.editor(cx).weight_edit_target().unwrap().0, mesh.id);
        assert_eq!(skins(cx), painted);
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        assert_eq!(skins(cx), before);
    });
}

#[gpui_kit::test]
fn group_bone_clicks_switch_without_painting_and_third_influence_tints_faces(
    cx: &mut TestAppContext,
) {
    let (h, mesh, _, bones) = enter_with_mesh(false, cx);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
    });
    present_canvas(&h, cx);
    let (bone_point, vertex_point) = h.in_window(cx, |w, cx| {
        let editor = &h.view.read(cx).editor;
        let controls = editor.bone_weight_controls().unwrap();
        assert_eq!(controls.bones.len(), 3);
        assert!(!controls.colors.contains_key(&bones[3]));
        let overlay = editor.overlay();
        let bone = overlay
            .bones
            .iter()
            .find(|b| b.color.unwrap() >> 8 == controls.colors[&bones[2]])
            .unwrap();
        let origin = w.find("canvas-body").bounds().origin;
        let vertex = overlay.weight_pies[0].position;
        (
            origin + point(px(bone.origin.x), px(bone.origin.y)),
            origin + point(px(vertex.x), px(vertex.y)),
        )
    });
    let before = h
        .view
        .read_with(cx, |v, _| v.editor.overlay().weight_triangles.clone());
    for mode in [
        "weight-direct",
        "weight-remove",
        "weight-replace",
        "weight-add",
    ] {
        h.in_window(cx, |w, cx| {
            w.click(format!("bone-item-Skeletal(Bone):{}", bones[0]), cx);
            assert_eq!(
                h.editor(cx).bone_weight_controls().unwrap().active,
                bones[0]
            );
            w.click(mode, cx);
            press(w, bone_point, cx);
            release(w, bone_point, cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(editor.bone_weight_controls().unwrap().active, bones[2]);
            assert_eq!(
                editor
                    .document()
                    .unwrap()
                    .context()
                    .selection
                    .as_ref()
                    .unwrap()
                    .id,
                mesh.id
            );
            assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
            assert_eq!(editor.overlay().weight_triangles, before);
            assert!(
                w.try_find(format!("bone-item-Group:influences:{}", bones[2]))
                    .is_none()
            );
        });
    }
    h.in_window(cx, |w, cx| {
        press(w, vertex_point, cx);
        release(w, vertex_point, cx);
    });
    present_canvas(&h, cx);
    h.view.read_with(cx, |v, _| {
        let editor = &v.editor;
        let overlay = editor.overlay();
        let pie = &overlay.weight_pies[0];
        assert_eq!(pie.slices.len(), 3);
        let colors = editor.bone_weight_controls().unwrap().colors;
        for (i, weight) in [0.4, 0.4, 0.2].into_iter().enumerate() {
            assert_eq!(pie.slices[i].0, colors[&bones[i]]);
            assert!((pie.slices[i].1 - weight).abs() < 1e-5);
        }
        assert_ne!(overlay.weight_triangles, before);
        let [r, g, b] = [16, 8, 0].map(|shift| {
            pie.slices
                .iter()
                .map(|&(rgb, w)| ((rgb >> shift) & 255u32) as f32 * w)
                .sum::<f32>()
                .round() as u8
        });
        assert!(
            overlay
                .weight_triangles
                .iter()
                .flatten()
                .any(|&(p, rgba)| p == pie.position && rgba == u32::from_be_bytes([r, g, b, 224]))
        );
        assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    });
    h.in_window(cx, |w, _| {
        assert!(
            w.find(format!("bone-item-Group:influences:{}", bones[2]))
                .visible()
        );
    });
    // A drag starting on another bone continues painting the originally active bone.
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Undo).unwrap();
        v.editor
            .execute(EditorCommand::SetWeightBone(bones[0].clone()))
            .unwrap();
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        assert!(
            w.try_find(format!("bone-item-Group:influences:{}", bones[2]))
                .is_none()
        );
        press(w, bone_point, cx);
        slide(w, vertex_point, false, cx);
        release(w, vertex_point, cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.bone_weight_controls().unwrap().active, bones[0]);
        let skin = editor
            .document()
            .unwrap()
            .skeletal_document()
            .mesh(&mesh.id)
            .unwrap()
            .skinning
            .clone()
            .unwrap();
        assert!((skin.vertices[0].influences[0].bind.weight - 0.7).abs() < 1e-5);
    });
}

#[gpui_kit::test]
fn bone_weights_drag_presents_candidate_and_rolls_back(cx: &mut TestAppContext) {
    let (h, mesh, path, _) = enter_with_mesh(false, cx);
    for cancel in [true, false] {
        let (at, slot, history) = h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let view = h.view.read(cx);
            let overlay = view.editor.overlay();
            assert!(overlay.warp_frame_lines.is_empty());
            assert!(overlay.handles.is_empty());
            assert!(!overlay.lines.is_empty());
            assert!(!overlay.weight_pies.is_empty());
            assert!(overlay.bones.iter().any(|b| b.selected));
            let (slot, pie) = overlay
                .weight_pies
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| a.position.y.total_cmp(&b.position.y))
                .unwrap();
            let at = w.find("canvas-body").bounds().origin
                + point(px(pie.position.x), px(pie.position.y));
            let history = view.editor.document().unwrap().history_lengths();
            press(w, at, cx);
            (at, slot, history)
        });
        for dy in [8., 16.] {
            let work = h.in_window(cx, |w, cx| {
                let trace = zipzi_core::benchmark::Capture::start();
                slide(w, at - point(px(0.), px(dy)), false, cx);
                trace.finish()
            });
            assert!(work.get("editor.object_index_build").is_none(), "{work:?}");
            assert_eq!(
                work.get("core.freeze_candidate").map(|x| x.calls),
                Some(1),
                "{work:?}"
            );
            present_canvas(&h, cx);
            h.view.read_with(cx, |view, _| {
                assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                let d = view.editor.document().unwrap();
                assert_eq!(d.history_lengths(), history);
                let controls = view.editor.bone_weight_controls().unwrap();
                assert_eq!(controls.selected, 1);
                assert!((controls.uniform.unwrap() - (0.5 + dy / 100.)).abs() < 0.0001);
                let model = d.skeletal_document();
                let updated = &model
                    .mesh(&mesh.id)
                    .unwrap()
                    .skinning
                    .as_ref()
                    .unwrap()
                    .vertices[slot];
                let weight = updated.influences[1].bind.weight;
                let shown = &view
                    .modeling_frame()
                    .unwrap()
                    .canvas
                    .geometry
                    .mesh(&mesh.id)
                    .unwrap()
                    .vertices[slot];
                assert!((shown.1.x - mesh.base_positions[slot].x - 10. * weight).abs() < 0.002);
            });
        }
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, at - point(px(0.), px(16.)), cx);
        });
        h.view.update(cx, |v, _| {
            if !cancel {
                assert_eq!(
                    v.editor.document().unwrap().history_lengths().0,
                    history.0 + 1
                );
                v.editor.execute(EditorCommand::Undo).unwrap();
            }
            let d = v.editor.document().unwrap();
            assert_eq!(d.history_lengths().0, history.0);
            assert_eq!(
                d.skeletal_document()
                    .mesh(&mesh.id)
                    .unwrap()
                    .skinning
                    .as_ref()
                    .unwrap()
                    .vertices[slot]
                    .influences[0]
                    .bind
                    .weight,
                0.5
            );
        });
        present_canvas(&h, cx);
    }

    // Start in the feather, move to the center, and retrace the same segment.
    use crate::tool_cursors::ToolCursor::Brush;
    use Operation::{Add, Remove, Replace};
    for (button, base, held_button, held, goal) in [
        ("weight-add", Add, "weight-remove", Remove, 0.3_f32),
        ("weight-remove", Remove, "weight-add", Add, 0.7),
        ("weight-replace", Replace, "weight-replace", Replace, 0.4),
    ] {
        let alt = Modifiers {
            alt: true,
            ..Default::default()
        };
        let (at, slot, history) = h.in_window(cx, |w, cx| {
            w.click("weight-direct", cx);
            option(w, true, cx);
            w.render_frame(cx);
            assert_eq!(w.find("weight-direct").checked(), Some(true));
            option(w, false, cx);
            let overlay = h.editor(cx).overlay();
            let (slot, pie) = overlay
                .weight_pies
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| a.position.y.total_cmp(&b.position.y))
                .unwrap();
            let at = w.find("canvas-body").bounds().origin
                + point(px(pie.position.x), px(pie.position.y));
            press(w, at, cx);
            release(w, at, cx);
            w.render_frame(cx);
            if button == "weight-replace" {
                w.click("weight-add", cx);
                h.view.update(cx, |v, _| {
                    let mut settings = v.editor.bone_brush_settings();
                    settings.weight = goal;
                    v.editor
                        .execute(EditorCommand::SetBoneBrushSettings(settings))
                        .unwrap();
                });
            }
            w.click(button, cx);
            w.render_frame(cx);
            let start = at - point(px(29.), px(0.));
            w.dispatch_event(
                MouseMoveEvent {
                    position: start,
                    pressed_button: None,
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            let cursor = |w: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                w.render_frame(cx);
                let view = h.view.read(cx);
                view.viewport_surface(view.presentation.viewport_slots[0], cx)
                    .unwrap()
                    .read(cx)
                    .tool_cursor_kind
            };
            assert_eq!(cursor(w, cx), Some(Brush(base)));
            option(w, true, cx);
            assert_eq!(cursor(w, cx), Some(Brush(held)));
            assert_eq!(w.find(held_button).checked(), Some(true));
            assert_eq!(cx.cursor_hide_mode(), gpui_kit::CursorHideMode::Never);
            option(w, false, cx);
            assert_eq!(cursor(w, cx), Some(Brush(base)));
            assert_eq!(w.find(button).checked(), Some(true));
            let history = h.document(cx).history_lengths().0;
            option(w, true, cx);
            press_with_modifiers(w, start, alt, cx);
            assert_eq!(cursor(w, cx), Some(Brush(held)));
            (at, slot, history)
        });
        present_canvas(&h, cx);
        let mut last = 0.5;
        for x in [24., 12., 24.] {
            let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
            let observed = notifications.clone();
            let subscription =
                cx.update(|cx| cx.observe(&h.view, move |_, _| observed.set(observed.get() + 1)));
            h.in_window(cx, |w, cx| {
                w.dispatch_event(
                    MouseMoveEvent {
                        position: at - point(px(x), px(0.)),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: alt,
                    }
                    .to_platform_input(),
                    cx,
                )
            });
            cx.run_until_parked();
            assert_eq!(notifications.get(), 0, "owner notified during {button}");
            drop(subscription);
            present_canvas(&h, cx);
            let w = h.view.read_with(cx, |view, _| {
                assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                let controls = view.editor.bone_weight_controls().unwrap();
                let doc = view.editor.document().unwrap();
                let model = doc.skeletal_document();
                let skin = model.mesh(&mesh.id).unwrap().skinning.as_ref().unwrap();
                for (j, v) in skin.vertices.iter().enumerate() {
                    if j != slot {
                        assert_eq!(v.influences[0].bind.weight, 0.5);
                    }
                }
                assert_eq!(controls.selected, 1);
                let observed = controls.uniform.unwrap();
                let overlay = view.editor.overlay();
                assert!(overlay.warp_frame_lines.is_empty());
                assert!((overlay.weight_pies[slot].slices[0].1 - observed).abs() < 0.0001);
                let shown = &view
                    .modeling_frame()
                    .unwrap()
                    .canvas
                    .geometry
                    .mesh(&mesh.id)
                    .unwrap()
                    .vertices[slot];
                assert!(
                    (shown.1.x
                        - mesh.base_positions[slot].x
                        - 10. * skin.vertices[slot].influences[1].bind.weight)
                        .abs()
                        < 0.002
                );
                observed
            });
            if last == 0.5 {
                assert!((w - 0.5).abs() > 0.0001 && (goal - w).abs() > 0.0001);
            } else {
                assert!((w - goal).abs() < 0.0001);
            }
            last = w;
        }
        h.in_window(cx, |w, cx| {
            option(w, false, cx);
            w.render_frame(cx);
            assert_eq!(w.find(button).checked(), Some(true));
            let current = |cx: &App| {
                h.editor(cx)
                    .bone_weight_controls()
                    .unwrap()
                    .uniform
                    .unwrap()
            };
            assert!(
                (current(cx) - goal).abs() < 0.0001,
                "stationary Option release painted"
            );
            let end = at - point(px(12.), px(0.));
            slide(w, end, false, cx);
            if base != Replace {
                assert!((current(cx) - 0.5).abs() < 0.0001, "stroke did not reverse");
                // Switch back and paint a short segment in the original direction.
                option(w, true, cx);
                w.dispatch_event(
                    MouseMoveEvent {
                        position: at,
                        pressed_button: Some(MouseButton::Left),
                        modifiers: alt,
                    }
                    .to_platform_input(),
                    cx,
                );
                assert!((current(cx) - goal).abs() < 0.0001);
                option(w, false, cx);
                if base == Remove {
                    w.press("escape", cx);
                }
                release(w, at, cx);
            } else {
                release(w, end, cx);
            }
            assert_eq!(
                h.document(cx).history_lengths().0,
                history + usize::from(base != Remove)
            );
        });
        h.view.update(cx, |v, _| {
            if base != Remove {
                v.editor.execute(EditorCommand::Undo).unwrap();
            }
            assert_eq!(v.editor.bone_weight_controls().unwrap().uniform, Some(0.5));
        });
        present_canvas(&h, cx);
    }

    h.in_window(cx, |w, cx| {
        w.click("weight-direct", cx);
        w.render_frame(cx);
        assert!(w.try_find("weight-apply").is_none());
        assert!(w.try_find("bone-weight-strength").is_none());
        let overlay = h.editor(cx).overlay();
        let pie = overlay.weight_pies.iter().find(|p| p.selected).unwrap();
        let at =
            w.find("canvas-body").bounds().origin + point(px(pie.position.x), px(pie.position.y));
        let end = at - point(px(0.), px(10.));
        press(w, at, cx);
        slide(w, end, false, cx);
        release(w, end, cx);
    });
    present_canvas(&h, cx);
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        assert!((v.editor.bone_weight_controls().unwrap().uniform.unwrap() - 0.6).abs() < 0.0001);
    });
    h.in_window(cx, |w, cx| {
        let overlay = h.editor(cx).overlay();
        let pie = overlay.weight_pies.iter().find(|p| p.selected).unwrap();
        let at =
            w.find("canvas-body").bounds().origin + point(px(pie.position.x), px(pie.position.y));
        press(w, at, cx);
        release(w, at, cx);
        w.press("escape", cx);
    });
    h.view.update(cx, |v, _| {
        assert_eq!(v.editor.bone_weight_controls().unwrap().selected, 0);
        let saved = path.with_file_name("painted.zipzi");
        let id = v.editor.active_id().unwrap();
        let task = v.editor.prepare_save(id, &saved, false).unwrap();
        v.editor.finish_save(&mut task.run()).unwrap();
        let reopened = zipzi_editor_core::Document::open(&saved).unwrap();
        let current = v.editor.document().unwrap().skeletal_document();
        assert_eq!(
            current.mesh(&mesh.id).unwrap().skinning,
            reopened
                .skeletal_document()
                .mesh(&mesh.id)
                .unwrap()
                .skinning
        );
    });
}

#[gpui_kit::test]
fn rigid_bind_auto_append_and_reopen(cx: &mut TestAppContext) {
    let (h, mesh, path, bones) = enter_with_mesh(true, cx);
    let read_mesh = |cx: &TestAppContext| {
        h.view.read_with(cx, |v, _| {
            v.editor
                .document()
                .unwrap()
                .skeletal_document()
                .mesh(&mesh.id)
                .unwrap()
                .clone()
        })
    };
    let original = read_mesh(cx);
    h.in_window(cx, |w, cx| {
        assert!(h.editor(cx).can_bind_selected_mesh());
        w.click("weight-bind", cx);
        w.render_frame(cx);
        assert!(w.find("binding-overlap").visible());
        let overlay = h.editor(cx).overlay();
        assert_eq!(overlay.bones.len(), bones.len());
        let parent_origin = overlay.bones.iter().find(|b| b.selected).unwrap().origin;
        assert_eq!(
            h.editor(cx)
                .overlay()
                .bones
                .iter()
                .filter(|b| b.selected)
                .count(),
            1
        );
        let at =
            w.find("canvas-body").bounds().origin + point(px(parent_origin.x), px(parent_origin.y));
        press(w, at, cx);
        release(w, at, cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(0));
        w.click("weight-bind", cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(0));
        press(w, at, cx);
        release(w, at, cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(1));
        assert_ne!(w.find("weight-bind").disabled(), Some(true));
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        w.click(format!("bone-item-Skeletal(Bone):{}", bones[0]), cx);
        // Click the original rigid parent twice on canvas to deselect and reselect it.
        let parent_point =
            w.find("canvas-body").bounds().origin + point(px(parent_origin.x), px(parent_origin.y));
        for count in [1, 2] {
            press(w, parent_point, cx);
            release(w, parent_point, cx);
            assert_eq!(
                h.editor(cx)
                    .overlay()
                    .bones
                    .iter()
                    .filter(|b| b.selected)
                    .count(),
                count
            );
        }
        w.press("enter", cx);
        assert!(
            h.view.read(cx).feedback.error.is_none(),
            "{:?}",
            h.view.read(cx).feedback.error
        );
    });
    present_canvas(&h, cx);
    let converted = read_mesh(cx);
    assert_eq!(converted.parent_id, original.parent_id);
    assert_eq!(converted.base_positions, original.base_positions);
    let reference = converted.skinning.as_ref().unwrap().reference.unwrap();
    for (value, expected) in reference.into_iter().zip([128., 128., 1., 0., 0., 1.]) {
        assert!((value - expected).abs() < f64::EPSILON);
    }
    h.view.read_with(cx, |v, _| {
        let model = v.editor.document().unwrap().skeletal_document();
        assert_eq!(model.slot_member(&mesh.id).unwrap().0.bone_id, bones[2]);
    });
    let initial = converted.skinning.as_ref().unwrap();
    for (&p, v) in mesh.base_positions.iter().zip(initial.vertices.iter()) {
        assert_eq!(v.influences.len(), 2);
        let sum: f32 = v.influences.iter().map(|i| i.bind.weight).sum();
        assert!((sum - 1.).abs() < 1e-5);
        for i in &v.influences {
            let offset = if i.bind.bone_id == bones[0] { 128. } else { 0. };
            assert!((i.bind.local.x - p.x - offset).abs() < 1e-3);
            assert!((i.bind.local.y - p.y - offset).abs() < 1e-3);
        }
    }
    assert!(
        initial
            .vertices
            .windows(2)
            .any(
                |v| (v[0].influences[0].bind.weight - v[1].influences[0].bind.weight).abs() > 1e-4
            )
    );
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Undo).unwrap();
    });
    assert_eq!(read_mesh(cx), original);
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Redo).unwrap();
    });
    assert_eq!(read_mesh(cx), converted);
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        let state = h.document(cx).skeletal_document();
        assert_ne!(state.bone_record(&bones[4]).unwrap().part(), mesh.part_id);
        w.click("weight-bind", cx);
        w.click(format!("bone-item-Skeletal(Bone):{}", bones[4]), cx);
        w.click("weight-bind", cx);
    });
    let appended = read_mesh(cx);
    for (old, new) in initial
        .vertices
        .iter()
        .zip(appended.skinning.as_ref().unwrap().vertices.iter())
    {
        assert_eq!(new.influences.len(), 3);
        assert_eq!(new.influences[..2], old.influences);
        assert_eq!(new.influences[2].bind.bone_id, bones[4]);
        assert_eq!(new.influences[2].bind.weight, 0.);
    }
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.click("weight-auto", cx);
        w.render_frame(cx);
        w.within("popup-menu").click(0, cx);
    });
    let automatic = read_mesh(cx);
    assert!(
        automatic
            .skinning
            .as_ref()
            .unwrap()
            .vertices
            .iter()
            .all(|v| v.influences[2].bind.weight > 0.)
    );
    h.view.update(cx, |v, _| {
        let saved = path.with_file_name("bound.zipzi");
        let task = v
            .editor
            .prepare_save(v.editor.active_id().unwrap(), &saved, false)
            .unwrap();
        v.editor.finish_save(&mut task.run()).unwrap();
        let reopened = zipzi_editor_core::Document::open(&saved).unwrap();
        assert_eq!(
            reopened.skeletal_document().mesh(&mesh.id).unwrap(),
            &automatic
        );
    });
}

#[gpui_kit::test]
fn update_bindings_holds_the_pose_while_reweighting_selected_vertices(cx: &mut TestAppContext) {
    let (h, mesh, _, _) = enter_with_mesh(false, cx);
    let skin = |cx: &TestAppContext| {
        h.view.read_with(cx, |v, _| {
            v.editor
                .document()
                .unwrap()
                .skeletal_document()
                .mesh(&mesh.id)
                .unwrap()
                .skinning
                .clone()
                .unwrap()
        })
    };
    let pies = |cx: &TestAppContext| {
        h.view
            .read_with(cx, |v, _| v.editor.overlay().weight_pies.clone())
    };
    let old = skin(cx);
    let before = pies(cx);
    let slot = before
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.position.y.total_cmp(&b.position.y))
        .unwrap()
        .0;
    let drag = |cx: &mut TestAppContext| {
        h.in_window(cx, |w, cx| {
            let p = h.editor(cx).overlay().weight_pies[slot].position;
            let at = w.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
            let end = at - point(px(0.), px(20.));
            press(w, at, cx);
            slide(w, end, false, cx);
            release(w, end, cx);
        });
        present_canvas(&h, cx);
    };
    drag(cx);
    assert!((pies(cx)[slot].position.x - before[slot].position.x).abs() > 0.1);
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Undo).unwrap();
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.click("weight-update", cx);
    });
    present_canvas(&h, cx);
    let updated = skin(cx);
    assert_ne!(updated, old);
    for (a, b) in updated.vertices.iter().zip(old.vertices.iter()) {
        for (i, j) in a.influences.iter().zip(&b.influences) {
            assert_eq!(i.bind.weight, j.bind.weight);
            assert_eq!(i.id, j.id);
        }
    }
    drag(cx);
    assert!((skin(cx).vertices[slot].influences[0].bind.weight - 0.7).abs() < 1e-5);
    for (a, b) in before.iter().zip(pies(cx)) {
        assert!(
            (a.position.x - b.position.x).abs() < 1e-3
                && (a.position.y - b.position.y).abs() < 1e-3
        );
    }
    let painted = skin(cx);
    h.in_window(cx, |w, cx| {
        w.click("weight-auto", cx);
        w.render_frame(cx);
        w.within("popup-menu").click(0, cx);
    });
    let auto = skin(cx);
    for (i, (a, b)) in painted
        .vertices
        .iter()
        .zip(auto.vertices.iter())
        .enumerate()
    {
        if i == slot {
            assert_ne!(a, b);
        } else {
            assert_eq!(a, b);
        }
    }
}

#[gpui_kit::test]
fn imported_shoulder_add_moves_sparse_vertex_until_update(cx: &mut TestAppContext) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../models/local/char000202/char000202.skel");
    if !path.is_file() {
        return;
    }
    let (mut doc, _) = zipzi_editor_core::Document::import_spine(&path).unwrap();
    let state = doc.skeletal_document();
    let mesh = state
        .mesh_order()
        .iter()
        .filter_map(|id| state.mesh(id))
        .find(|m| m.name == "Upper_ Body")
        .unwrap();
    let bone = state
        .bone_order()
        .iter()
        .filter_map(|id| state.bone_record(id))
        .find(|b| b.bone.name == "Pelvis2")
        .unwrap();
    let id = mesh.id.clone();
    let bone_id = bone.bone.id.clone();
    let bone_index = state
        .bone_order()
        .iter()
        .position(|id| id == &bone_id)
        .unwrap();
    let origin = state.prepared_rig().unwrap().unwrap().setup_worlds()[bone_index].origin;
    let vertex_id = 107;
    let skin = mesh.skinning.as_ref().unwrap();
    let slot = skin
        .vertices
        .iter()
        .position(|v| v.vertex_id == vertex_id)
        .unwrap();
    assert!(
        !skin.vertices[slot]
            .influences
            .iter()
            .any(|i| i.bind.bone_id == bone_id)
    );
    doc.navigate(ObjectRef::new(ObjectKind::Mesh, &id)).unwrap();
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        w.click("tool_bone_weights", cx);
        w.click("weight-add", cx);
        h.view.update(cx, |v, cx| {
            let editor = &mut v.editor;
            editor
                .execute(EditorCommand::SetWeightBone(bone_id.clone()))
                .unwrap();
            let mut settings = editor.bone_brush_settings();
            settings.weight = 0.25;
            settings.diameter = 12.;
            settings.hardness = 1.;
            let result = editor.execute(EditorCommand::SetBoneBrushSettings(settings));
            v.complete_edit(result, cx);
        });
    });
    let position = |cx: &TestAppContext| {
        h.view.read_with(cx, |v, _| {
            let frame = &v.modeling_frame().unwrap().canvas;
            frame
                .geometry
                .mesh(&id)
                .unwrap()
                .vertices
                .iter()
                .find(|(k, _)| *k == vertex_id)
                .unwrap()
                .1
        })
    };
    let before = position(cx);
    h.view.update(cx, |v, _| {
        let editor = &mut v.editor;
        let binding = editor.primary_viewport_binding().unwrap();
        editor.set_viewport_zoom(binding, 3.4, None).unwrap();
        let pan = editor.view().pan;
        editor
            .pan_viewport(
                binding,
                zipzi_editor_core::ViewportPoint {
                    x: -before.x * 3.4 - pan.x,
                    y: before.y * 3.4 - pan.y,
                },
            )
            .unwrap();
    });
    present_canvas(&h, cx);
    for updated in [false, true] {
        if updated {
            h.in_window(cx, |w, cx| w.click("weight-update", cx));
            present_canvas(&h, cx);
        }
        h.in_window(cx, |w, cx| {
            let p = h.editor(cx).overlay().weight_pies[slot].position;
            let at = w.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
            press(w, at, cx);
            release(w, at, cx);
            assert!(
                h.view.read(cx).feedback.error.is_none(),
                "{:?}",
                h.view.read(cx).feedback.error
            );
        });
        present_canvas(&h, cx);
        let after = position(cx);
        let amount = if updated { 0. } else { 0.25 };
        assert!(
            (f64::from(after.x) - ((1. - amount) * f64::from(before.x) + amount * origin[0])).abs()
                < 0.02,
            "{after:?} {before:?} {origin:?}"
        );
        assert!(
            (f64::from(after.y) - ((1. - amount) * f64::from(before.y) + amount * origin[1])).abs()
                < 0.02
        );
        h.view.update(cx, |v, _| {
            let model = v.editor.document().unwrap().skeletal_document();
            let local = &model.mesh(&id).unwrap().skinning.as_ref().unwrap().vertices[slot]
                .influences
                .iter()
                .find(|i| i.bind.bone_id == bone_id)
                .unwrap()
                .bind;
            assert!((local.weight - 0.25).abs() < 1e-5);
            if !updated {
                assert_eq!(local.local, zipzi_core::Vec2::default());
            }
            v.editor.execute(EditorCommand::Undo).unwrap();
        });
        present_canvas(&h, cx);
        let restored = position(cx);
        assert!((restored.x - before.x).abs() < 0.02 && (restored.y - before.y).abs() < 0.02);
    }
}

#[gpui_kit::test]
fn shared_sparse_fixture_matches_canvas_weights_and_positions(cx: &mut TestAppContext) {
    #[derive(serde::Deserialize)]
    struct Case {
        setup: Vec<zipzi_sdk::Command>,
        mesh: String,
        bone: String,
        positions: Vec<zipzi_core::Vec2>,
    }
    let case: Case =
        serde_json::from_str(include_str!("../../../../fixtures/sparse-weights.json")).unwrap();
    let mut session = document_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        zipzi_core::Canvas::new(32., 32., Default::default(), 1.),
    )
    .unwrap();
    let resources = zipzi_sdk::ResourceStore::default();
    document_fixture::publish_fixture(&mut session, "Sparse mesh", |commands| {
        for command in case.setup {
            commands.execute(command, &resources, Default::default(), &Default::default())?;
        }
        Ok(())
    })
    .unwrap();
    let assets = tempfile::tempdir().unwrap();
    let path = assets.path().join("sparse.zipzi");
    document_fixture::save_fixture(&mut session, &path).unwrap();
    let mut document = zipzi_editor_core::Document::open(&path).unwrap();
    document
        .navigate(ObjectRef::new(ObjectKind::Mesh, &case.mesh))
        .unwrap();
    let h = setup_with_document(cx, document, assets);
    present_canvas(&h, cx);
    h.in_window(cx, |window, cx| {
        window.activate_window();
        window.click("tool_bone_weights", cx);
        window.click("weight-direct", cx);
        h.view.update(cx, |v, _| {
            let editor = &mut v.editor;
            editor
                .execute(EditorCommand::SetWeightBone(case.bone.clone()))
                .unwrap();
            let binding = editor.primary_viewport_binding().unwrap();
            editor.set_viewport_zoom(binding, 12., None).unwrap();
        });
    });
    present_canvas(&h, cx);
    for slot in [0, 1] {
        h.in_window(cx, |window, cx| {
            let p = h.editor(cx).overlay().weight_pies[slot].position;
            let at = window.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
            let end = at - point(px(0.), px(25.));
            press(window, at, cx);
            slide(window, end, false, cx);
            release(window, end, cx);
        });
        present_canvas(&h, cx);
    }
    for updated in [false, true] {
        if updated {
            h.in_window(cx, |window, cx| window.click("weight-update", cx));
            present_canvas(&h, cx);
        }
        h.view.read_with(cx, |v, _| {
            let state = v.editor.document().unwrap().skeletal_document();
            let skin = state.mesh(&case.mesh).unwrap().skinning.as_ref().unwrap();
            let sparse = &skin.vertices[0].influences[1];
            let stored = &skin.vertices[1].influences[1];
            assert_eq!((sparse.id, stored.id), (0, 13));
            assert_eq!((sparse.bind.weight, stored.bind.weight), (0.25, 0.25));
            assert_eq!(
                sparse.bind.local,
                zipzi_core::Vec2::new(if updated { -3. } else { 0. }, 0.)
            );
            if !updated {
                assert_eq!(stored.bind.local, zipzi_core::Vec2::new(2., 4.));
            }
            let frame = &v.modeling_frame().unwrap().canvas;
            let vertices = &frame.geometry.mesh(&case.mesh).unwrap().vertices;
            assert_eq!(vertices.len(), case.positions.len());
            for ((_, p), q) in vertices.iter().zip(&case.positions) {
                assert!((p.x - q.x).hypot(p.y - q.y) < 1e-5);
            }
        });
    }
}

#[gpui_kit::test]
fn bone_tree_influences_follow_weight_tool_and_keep_mesh_selection(cx: &mut TestAppContext) {
    let (h, mesh, _, bones) = enter_with_mesh(false, cx);
    let item = |i: usize| format!("bone-item-influence:{}:{}", bones[i], mesh.id);
    let group = |i: usize| format!("bone-item-Group:influences:{}", bones[i]);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        assert_eq!(w.find("bone-tree-influences").checked(), Some(true));
        assert!(w.find(item(0)).visible());
        assert!(w.try_find(item(1)).is_none());
        // A stored binding with exactly zero weight is not a skinning edge.
        assert!(w.try_find(group(2)).is_none());
        w.click(format!("bone-item-Skeletal(Bone):{}", bones[1]), cx);
        w.render_frame(cx);
        assert!(w.find(item(1)).visible());
        assert!(w.try_find(item(0)).is_none());
        w.click(group(0), cx);
        w.render_frame(cx);
        assert!(w.find(item(0)).visible() && w.find(item(1)).visible());
        w.click(item(0), cx);
        w.render_frame(cx);
        let view = h.view.read(cx);
        assert_eq!(view.editor.bone_weight_controls().unwrap().active, bones[0]);
        assert_eq!(
            view.editor.workspace_selection(),
            [ObjectRef::new(ObjectKind::Mesh, &mesh.id)]
        );
        assert!(
            view.dock
                .as_ref()
                .unwrap()
                .bone_tree
                .read(cx)
                .movement_object()
                .is_none()
        );
        w.click("tool_select", cx);
        w.render_frame(cx);
        assert_eq!(w.find("bone-tree-influences").checked(), Some(false));
        assert!(w.try_find(group(0)).is_none());
    });
}

#[gpui_kit::test]
fn bone_tree_influences_preview_and_navigate_without_parenting(cx: &mut TestAppContext) {
    let (h, mesh, _, bones) = enter_with_mesh(false, cx);
    let group = format!("bone-item-Group:influences:{}", bones[0]);
    let alias = format!("bone-item-influence:{}:{}", bones[0], mesh.id);
    let bone = format!("bone-item-Skeletal(Bone):{}", bones[1]);
    let before = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().model_generation());
    h.in_window(cx, |w, cx| {
        w.click("tool_select", cx);
        h.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        assert!(w.try_find(group.clone()).is_none());
        assert!(w.find(format!("bone-item-Mesh:{}", mesh.id)).visible());
        assert!(w.find(format!("bone-vis-{}", mesh.id)).visible());
        w.click("bone-tree-influences", cx);
        w.render_frame(cx);
        assert!(w.try_find(alias.clone()).is_none());
        w.click(group.clone(), cx);
        w.render_frame(cx);
        w.click(bone.clone(), cx);
        w.render_frame(cx);
        assert!(w.find(alias.clone()).visible());
        assert!(
            w.try_find(format!("bone-vis-influence:{}:{}", bones[0], mesh.id))
                .is_none()
        );
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        let preview = |cx: &App| {
            let view = h.view.read(cx);
            let mut overlay = zipzi_editor_core::OverlaySnapshot::default();
            view.dock
                .as_ref()
                .unwrap()
                .bone_tree
                .read(cx)
                .preview_influence(view, &view.modeling_frame().unwrap().canvas, &mut overlay);
            !overlay.weight_triangles.is_empty()
        };
        assert!(!preview(cx));
        w.hover(alias.clone(), cx);
        w.render_frame(cx);
        assert!(preview(cx));
        assert_eq!(h.editor(cx).workspace_selection()[0].id, bones[1]);
        w.hover(group.clone(), cx);
        w.render_frame(cx);
        assert!(!preview(cx));
        let from = w.find(alias.clone()).bounds().center();
        let to = w.find(bone.clone()).bounds().center();
        w.drag(from, to, cx);
        w.render_frame(cx);
        w.click(alias.clone(), cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).workspace_selection(),
            [ObjectRef::new(ObjectKind::Mesh, &mesh.id)]
        );
        w.click("bone-tree-influences", cx);
        w.render_frame(cx);
        assert!(w.try_find(group.clone()).is_none());
        assert_eq!(h.document(cx).model_generation(), before);
    });
}

#[gpui_kit::test]
fn bone_tree_influences_viewport_reselects_the_same_mesh(cx: &mut TestAppContext) {
    check_influence_reselection(false, cx);
}

#[gpui_kit::test]
fn bone_tree_influences_timeline_reselects_the_same_mesh(cx: &mut TestAppContext) {
    check_influence_reselection(true, cx);
}

fn check_influence_reselection(timeline: bool, cx: &mut TestAppContext) {
    use gpui_kit::Focusable as _;
    use gpui_kit::{
        base::Placement,
        component::dock::{InsertTarget, PanelId},
    };
    use zipzi_editor_core::{CommandId, ModelPoint, PanelKind, TimelineRowId};
    let (h, mesh, _, bones) = enter_with_mesh(false, cx);
    let object = ObjectRef::new(ObjectKind::Mesh, &mesh.id);
    let main = format!("bone-item-Mesh:{}", mesh.id);
    let part_row = format!("parts-item-Mesh:{}", mesh.id);
    let alias = format!("bone-item-influence:{}:{}", bones[0], mesh.id);
    let query = if timeline { &mesh.name } else { &bones[0] };
    h.in_window(cx, |w, cx| {
        w.click("tool_select", cx);
        if timeline {
            h.view.update(cx, |v, cx| {
                // A third bone owns the row but has zero weight on this mesh.
                v.editor
                    .execute(EditorCommand::SetObjectProperty {
                        object: object.clone(),
                        field: zipzi_editor_core::property::mesh::ATTACHED_TO.path.into(),
                        value: serde_json::json!(bones[2]),
                    })
                    .unwrap();
                v.run_command(CommandId::ApplySpineLayout, w, cx)
            });
            crate::workspace::choose_layout(w, "layout-default", cx);
        }
        h.view.update(cx, |v, cx| {
            if timeline {
                let document = v.editor.active_id().unwrap();
                v.editor.create_timeline_motion(document).unwrap();
            }
            let dock = v.dock.as_ref().unwrap();
            dock.show(PanelKind::BoneTree, None, w, cx);
            // In the animation layout the hierarchy tabs normally share a pane.
            if !dock.displayed(PanelKind::PartsTree, cx) {
                let target = InsertTarget::Split {
                    node: dock.canvas_node(cx).unwrap(),
                    placement: Placement::Right,
                    size: Some(px(240.)),
                };
                if dock.contains(PanelKind::PartsTree, cx) {
                    let parts = PanelId::from(dock.part_tree.entity_id());
                    dock.area
                        .update(cx, |area, cx| area.move_panel(parts, target, w, cx));
                } else {
                    dock.show(PanelKind::PartsTree, Some(target), w, cx);
                }
            }
            assert!(dock.displayed(PanelKind::BoneTree, cx));
            assert!(dock.displayed(PanelKind::PartsTree, cx));
            v.redraw(cx);
        });
        w.render_frame(cx);
        if !timeline {
            // The two fixture meshes have identical geometry.
            let other = h.document(cx).skeletal_document().mesh_order()[1].clone();
            w.click(format!("bone-vis-{other}"), cx);
            w.render_frame(cx);
        }
        w.click("bone-tree-influences", cx);
        w.render_frame(cx);
        w.click("parts-tree-search", cx);
        w.input("no match", cx);
        w.click("bone-tree-search", cx);
        w.input(query, cx);
    });
    // Search changes reach the panel through a deferred input subscription.
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("bone-tree-search").value(), Some(query.as_str()));
        if timeline {
            assert!(
                w.find(format!("bone-item-influence:{}:{}", bones[1], mesh.id))
                    .visible()
            );
            w.click(format!("tree-expand-Skeletal(Bone):{}", bones[2]), cx);
            w.render_frame(cx);
        }
        w.click(alias.clone(), cx);
        w.render_frame(cx);
        let view = h.view.read(cx);
        assert_eq!(
            view.editor.workspace_selection(),
            std::slice::from_ref(&object)
        );
        assert!(
            view.dock
                .as_ref()
                .unwrap()
                .bone_tree
                .read(cx)
                .movement_object()
                .is_none()
        );
        assert!(w.try_find(main.clone()).is_none());
        assert!(w.try_find(part_row.clone()).is_none());
    });
    cx.run_until_parked();
    if !timeline {
        present_canvas(&h, cx);
    }
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        if timeline {
            let row = TimelineRowId::Object(object.clone());
            w.click(format!("timeline-label-{row:?}"), cx);
        } else {
            let frame = &h.view.read(cx).modeling_frame().unwrap().canvas;
            let p = frame.transform.to_viewport(ModelPoint { x: 156., y: 138. });
            w.click_at("canvas-body", point(px(p.x), px(p.y)), cx);
        }
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let view = h.view.read(cx);
        let dock = view.dock.as_ref().unwrap();
        assert_eq!(
            view.editor.workspace_selection(),
            std::slice::from_ref(&object)
        );
        assert_eq!(
            dock.bone_tree.read(cx).movement_object().as_ref(),
            Some(&object)
        );
        assert_eq!(dock.part_tree.read(cx).movement_object(), Some(object));
        assert_eq!(w.find("parts-tree-search").value(), Some("no match"));
        assert!(w.find(part_row).visible());
        assert_eq!(w.find("bone-tree-search").value(), Some(query.as_str()));
        assert!(w.find(main).visible() && w.find(alias).visible());
        let focus = if timeline {
            dock.timeline.read(cx).focus_handle(cx)
        } else {
            dock.active_viewport().read(cx).focus_handle(cx)
        };
        assert!(focus.is_focused(w));
    });
}

#[gpui_kit::test]
fn animation_weight_binding_and_vertex_selection_use_the_animation_mesh(cx: &mut TestAppContext) {
    use super::super::canvas::common::present_motion;
    use zipzi_editor_core::{AnimationEvaluator, CommandId};
    let (h, mesh, _, bones) = enter_with_mesh(true, cx);
    let mut evaluator = AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, _| {
            v.editor
                .execute(EditorCommand::SelectObjects(Vec::new()))
                .unwrap()
        });
        crate::workspace::choose_layout(w, "layout-default", cx);
        let doc = h.editor(cx).active_id().unwrap();
        h.view.update(cx, |v, cx| {
            v.editor.create_timeline_motion(doc).unwrap();
            v.editor.enter_setup_weights(doc).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.editor
                .select_workspace_objects(doc, vec![ObjectRef::new(ObjectKind::Mesh, &mesh.id)])
                .unwrap();
            present_motion(v, cx, &mut evaluator);
        });
        w.render_frame(cx);
        w.click("tool_bone_weights", cx);
        w.render_frame(cx);
        w.click("weight-bind", cx);
        h.view.update(cx, |v, cx| {
            assert_eq!(v.editor.weight_binding_count(), Some(1));
            v.editor
                .select_workspace_objects(doc, vec![ObjectRef::new(ObjectKind::Bone, &bones[0])])
                .unwrap();
            assert_eq!(v.editor.weight_binding_count(), Some(2));
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.press("space", cx);
        h.view.update(cx, |v, cx| {
            assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
            assert!(!v.editor.picking_weight_bones());
            assert!(!v.editor.animation().unwrap().playing);
            let (id, ..) = present_motion(v, cx, &mut evaluator);
            v.editor
                .dispatch(v.editor.command(CommandId::SelectAll))
                .unwrap();
            assert_eq!(v.editor.canvas_components().len(), mesh.vertex_ids.len());
            let overlay = v.editor.animation_object_overlay(id);
            assert_eq!(overlay.weight_pies.len(), mesh.vertex_ids.len());
            assert!(overlay.weight_pies.iter().all(|p| p.selected));
            v.editor
                .dispatch(v.editor.command(CommandId::Deselect))
                .unwrap();
            assert!(v.editor.canvas_components().is_empty());
            assert_eq!(v.editor.workspace_selection()[0].id, mesh.id);
            let document = v.editor.document().unwrap();
            assert!(document.context().selections.is_empty());
            assert_eq!(document.history_lengths(), (2, 0));
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert!(v.editor.bone_weight_controls().is_none());
        });
    });
}

#[gpui_kit::test]
fn animation_weight_brush_can_pick_before_painting_and_cancel_on_workspace_change(
    cx: &mut TestAppContext,
) {
    use super::super::canvas::common::present_motion;
    use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke};
    use zipzi_editor_core::{AnimationEvaluator, ModelPoint, ToolId};
    let (h, mesh, _, bones) = enter_with_mesh(false, cx);
    let mut evaluator = AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        crate::workspace::choose_layout(w, "layout-default", cx);
        let doc = h.editor(cx).active_id().unwrap();
        h.view.update(cx, |v, cx| {
            v.editor.create_timeline_motion(doc).unwrap();
            v.editor.enter_setup_weights(doc).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.editor.select_workspace_objects(doc, Vec::new()).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("tool_bone_weights", cx);
        let (_, transform, _) = h
            .view
            .update(cx, |v, cx| present_motion(v, cx, &mut evaluator));
        w.render_frame(cx);
        assert!(w.find("weight-select-mesh").visible());
        let origin = w.find("canvas-body").bounds().origin;
        let position = |x, y| {
            let p = transform.to_viewport(ModelPoint { x, y });
            origin + point(px(p.x), px(p.y))
        };
        let at = position(197., 166.);
        hover(w, at, cx);
        press(w, at, cx);
        release(w, at, cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_edit_target().unwrap().0, mesh.id);
        let (before, history) = h.view.update(cx, |v, cx| {
            v.editor
                .select_workspace_objects(doc, vec![ObjectRef::new(ObjectKind::Bone, &bones[1])])
                .unwrap();
            let controls = v.editor.bone_weight_controls().unwrap();
            assert_eq!(controls.active, bones[1]);
            assert_eq!(v.editor.workspace_selection()[0].id, mesh.id);
            let (id, ..) = present_motion(v, cx, &mut evaluator);
            let overlay = v.editor.animation_object_overlay(id);
            (
                overlay.weight_pies.clone(),
                v.editor.document().unwrap().history_lengths(),
            )
        });
        w.render_frame(cx);
        w.click("weight-add", cx);
        w.render_frame(cx);
        assert!(w.find("bone-weight-size").visible());
        let p = before
            .iter()
            .max_by(|a, b| a.position.x.total_cmp(&b.position.x))
            .unwrap()
            .position;
        let brush = origin + point(px(p.x), px(p.y));
        let diameter = h.editor(cx).bone_brush_settings().diameter;
        hover(w, brush, cx);
        w.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("b").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        let resize = brush - point(px(10.), px(0.));
        press(w, brush, cx);
        slide(w, resize, false, cx);
        release(w, resize, cx);
        w.dispatch_event(
            KeyUpEvent {
                keystroke: Keystroke::parse("b").unwrap(),
            }
            .to_platform_input(),
            cx,
        );
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.bone_brush_settings().diameter, diameter - 20.);
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        let mut current = |cx: &mut App| {
            h.view.update(cx, |v, cx| {
                let (id, ..) = present_motion(v, cx, &mut evaluator);
                assert!(v.editor.timeline_edit().is_none());
                v.editor.animation_object_overlay(id).weight_pies.clone()
            })
        };
        press(w, brush, cx);
        assert_ne!(current(cx), before);
        release(w, brush, cx);
        assert_ne!(current(cx), before);
        assert_eq!(h.document(cx).history_lengths().0, history.0 + 1);
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        assert_eq!(current(cx), before);
        press(w, brush, cx);
        assert!(h.document(cx).has_pending_edit());
        h.view.update(cx, |v, cx| {
            v.switch_workspace(zipzi_editor_core::LayoutTemplate::Modeling, w, cx)
        });
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.active_tool(), ToolId::BoneWeights);
        assert_eq!(
            editor.edit_target(),
            zipzi_editor_core::EditTarget::SetupWeights
        );
        assert_eq!(
            editor.bone_weight_controls().unwrap().mode,
            zipzi_editor_core::BoneWeightMode::Add
        );
        assert!(!editor.document().unwrap().has_pending_edit());
        assert_eq!(editor.document().unwrap().history_lengths().0, history.0);
    });
}

#[gpui_kit::test]
fn function_editor_requires_setup_before_weight_strokes(cx: &mut TestAppContext) {
    use super::super::canvas::common::present_motion;
    use zipzi_editor_core::{
        AnimationEvaluator, MotionSelection, PropertyPatch, PropertyScope, PropertyValue,
        TimelineChannelId, TimelineCommand, property::motion::NAME,
    };
    let (h, mesh, path, bones) = enter_with_mesh(false, cx);
    let other = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .mesh_order()[1]
            .clone()
    });
    let mut evaluator = AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        let doc = h.editor(cx).active_id().unwrap();
        h.view.update(cx, |v, _| {
            v.editor
                .execute_for(
                    doc,
                    EditorCommand::SelectObject(ObjectRef::new(ObjectKind::Mesh, &other)),
                )
                .unwrap()
        });
        crate::workspace::choose_layout(w, "layout-default", cx);
        let inspect = |v: &mut crate::EditorView,
                       cx: &mut gpui_kit::Context<_>,
                       eval: &mut AnimationEvaluator| {
            let (id, _, frame) = present_motion(v, cx, eval);
            let overlay = v.editor.animation_object_overlay(id);
            (
                frame
                    .drawables
                    .iter()
                    .find(|d| d.id == mesh.id)
                    .unwrap()
                    .positions
                    .clone(),
                overlay.weight_pies.clone(),
            )
        };
        let select = |v: &mut crate::EditorView, clip: &str| {
            v.editor
                .select_motion(
                    doc,
                    MotionSelection {
                        clip_id: clip.to_owned(),
                        entry: None,
                    },
                )
                .unwrap()
        };
        let (clips, other_pose) = h.view.update(cx, |v, cx| {
            let clips = [12., -8.].map(|x| {
                let clip = v.editor.create_timeline_motion(doc).unwrap();
                v.editor
                    .execute_timeline(
                        doc,
                        TimelineCommand::WriteValue {
                            channel: TimelineChannelId::Property(StateProperty::Bone {
                                bone: bones[0].clone(),
                                channel: zipzi_core::skeleton::BoneChannel::X,
                            }),
                            track_id: None,
                            selected_key: None,
                            value: x,
                        },
                    )
                    .unwrap();
                v.editor
                    .execute_timeline(
                        doc,
                        TimelineCommand::WriteMeshDeform {
                            mesh: mesh.id.clone(),
                            vertex: mesh.vertex_ids[0],
                            influence: Some(0),
                            selected_key: None,
                            x: Some(x),
                            y: None,
                        },
                    )
                    .unwrap();
                clip
            });
            select(v, &clips[0]);
            let other_pose = inspect(v, cx, &mut evaluator).0;
            select(v, &clips[1]);
            v.editor
                .select_workspace_objects(doc, vec![ObjectRef::new(ObjectKind::Mesh, &mesh.id)])
                .unwrap();
            let d = v.editor.document().unwrap();
            let object = ObjectRef::new(ObjectKind::Motion, &clips[1]);
            let patch = PropertyPatch {
                scope: PropertyScope::Resource {
                    revision: d.model_generation(),
                },
                expected: [(
                    NAME.key,
                    d.property_values(&object).unwrap()[&NAME.key].clone(),
                )]
                .into(),
                changes: [(NAME.key, PropertyValue::Text("Idle".into()))].into(),
            };
            v.editor
                .commit_properties(v.editor.editing_context_token().unwrap(), object, patch)
                .unwrap();
            let fps = v.editor.timeline_projection().unwrap().fps;
            v.editor.seek_timeline(doc, 30. / fps).unwrap();
            v.redraw(cx);
            (clips, other_pose)
        });
        w.render_frame(cx);
        let label = w.find("edit-function").label().unwrap().to_owned();
        assert_eq!(label, "Idle");
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.current_function_name().as_deref(), Some("Idle"));
        assert_eq!(
            editor.animation().unwrap().edit_time,
            30. / editor.timeline_projection().unwrap().fps
        );
        let d = h.document(cx);
        let skinning = d
            .skeletal_document()
            .mesh(&mesh.id)
            .unwrap()
            .skinning
            .clone();
        let history = d.history_lengths();
        let keys = clips.clone().map(|id| d.motion_definition(&id).unwrap());
        let time = editor.animation().unwrap().edit_time;
        w.click("dock-toggle-Bottom", cx);
        w.render_frame(cx);
        assert!(w.try_find("function-editor").is_none());
        w.click("edit-function", cx);
        w.render_frame(cx);
        w.simulate_next_frame(cx);
        assert!(w.try_find("function-open").is_none());
        assert!(w.find("function-tabs").visible());
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.animation().unwrap().edit_time, time);
        assert_eq!(editor.current_function_name().as_deref(), Some("Idle"));
        w.click("dock-toggle-Bottom", cx);
        w.render_frame(cx);
        assert!(w.try_find("function-editor").is_none());
        crate::workspace::choose_layout(w, "layout-modeling", cx);
        w.render_frame(cx);
        assert!(w.try_find("function-editor").is_none());
        assert_eq!(w.find("edit-function").label(), Some(label.as_str()));
        w.click("tool_bone_weights", cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).active_tool(),
            zipzi_editor_core::ToolId::BoneWeights
        );
        assert!(w.try_find("weight-setup").is_none());
        assert!(w.try_find("weight-vertex-count").is_none());
        assert!(w.find("weight-direct").visible());
        assert_eq!(w.find("edit-function").label(), Some(label.as_str()));
        let idle_pose = h.view.update(cx, |v, cx| inspect(v, cx, &mut evaluator));
        w.render_frame(cx);
        let canvas = w.find("canvas-body").bounds();
        let pie = idle_pose
            .1
            .iter()
            .filter(|p| p.position.y > 50.)
            .min_by(|a, b| a.position.y.total_cmp(&b.position.y))
            .unwrap();
        let origin = canvas.origin + point(px(pie.position.x), px(pie.position.y));
        press(w, origin, cx);
        slide(w, origin - point(px(0.), px(19.)), false, cx);
        release(w, origin - point(px(0.), px(19.)), cx);
        w.render_frame(cx);
        let view = h.view.read(cx);
        assert!(
            view.feedback
                .error
                .as_ref()
                .is_some_and(|s| s.contains("Setup")),
            "{:?}",
            view.feedback.error
        );
        assert_eq!(w.find("edit-function").label(), Some(label.as_str()));
        let d = view.editor.document().unwrap();
        assert!(!d.has_pending_edit());
        assert_eq!(d.history_lengths(), history);
        assert_eq!(
            d.skeletal_document().mesh(&mesh.id).unwrap().skinning,
            skinning
        );
        assert_eq!(
            clips.clone().map(|id| d.motion_definition(&id).unwrap()),
            keys
        );
        assert_eq!(
            view.editor.edit_target(),
            zipzi_editor_core::EditTarget::Motion
        );
        w.click("edit-posed-weights", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            assert_eq!(
                v.editor.edit_target(),
                zipzi_editor_core::EditTarget::SetupWeights
            );
            assert!(v.editor.seek_timeline(doc, 0.2).is_err());
            assert_eq!(inspect(v, cx, &mut evaluator).0, idle_pose.0);
        });
        w.render_frame(cx);
        for cancel in [true, false] {
            press(w, origin, cx);
            for distance in [8., 19.] {
                let trace = zipzi_core::benchmark::Capture::start();
                slide(w, origin - point(px(0.), px(distance)), false, cx);
                let work = trace.finish();
                assert!(work.get("editor.object_index_build").is_none(), "{work:?}");
                assert_eq!(
                    work.get("core.freeze_candidate").map(|event| event.calls),
                    Some(1),
                    "{work:?}"
                );
                h.view.update(cx, |v, cx| {
                    assert!(
                        v.editor.document().unwrap().has_pending_edit(),
                        "{:?}",
                        v.feedback.error
                    );
                    assert!(v.editor.timeline_edit().is_none());
                    let (vertices, pies) = inspect(v, cx, &mut evaluator);
                    assert_ne!(vertices, idle_pose.0);
                    assert_ne!(pies, idle_pose.1);
                    let controls = v.editor.bone_weight_controls().unwrap();
                    assert!((controls.uniform.unwrap() - (0.5 + distance / 100.)).abs() < 1e-5);
                    let d = v.editor.document().unwrap();
                    assert_eq!(d.history_lengths(), history);
                    assert_eq!(
                        keys,
                        clips.clone().map(|id| d.motion_definition(&id).unwrap())
                    );
                    assert_eq!(d.context().selection.as_ref().unwrap().id, other);
                });
            }
            if cancel {
                w.press("escape", cx);
            } else {
                release(w, origin - point(px(0.), px(19.)), cx);
            }
            h.view.update(cx, |v, cx| {
                assert!(!v.editor.document().unwrap().has_pending_edit());
                let (result, _) = inspect(v, cx, &mut evaluator);
                assert_eq!(result == idle_pose.0, cancel);
            });
        }
        h.view.update(cx, |v, cx| {
            let d = v.editor.document().unwrap();
            assert_eq!(d.history_lengths().0, history.0 + 1);
            assert_ne!(
                d.skeletal_document().mesh(&mesh.id).unwrap().skinning,
                skinning
            );
            assert_eq!(
                keys,
                clips.clone().map(|id| d.motion_definition(&id).unwrap())
            );
            let dest = path.with_file_name("animation-weights.zipzi");
            let mut save = v.editor.prepare_save(doc, &dest, false).unwrap().run();
            v.editor.finish_save(&mut save).unwrap();
            let reopened = zipzi_editor_core::Document::open(&dest).unwrap();
            assert_eq!(
                reopened
                    .skeletal_document()
                    .mesh(&mesh.id)
                    .unwrap()
                    .skinning,
                v.editor
                    .document()
                    .unwrap()
                    .skeletal_document()
                    .mesh(&mesh.id)
                    .unwrap()
                    .skinning
            );
            assert_eq!(
                keys,
                clips
                    .clone()
                    .map(|id| reopened.motion_definition(&id).unwrap())
            );
            select(v, &clips[0]);
            assert_ne!(inspect(v, cx, &mut evaluator).0, other_pose);
            v.editor.execute(EditorCommand::Undo).unwrap();
            let d = v.editor.document().unwrap();
            assert_eq!(d.history_lengths().0, history.0);
            assert_eq!(
                d.skeletal_document().mesh(&mesh.id).unwrap().skinning,
                skinning
            );
            assert_eq!(
                clips.clone().map(|id| d.motion_definition(&id).unwrap()),
                keys
            );
            assert_eq!(inspect(v, cx, &mut evaluator).0, other_pose);
            select(v, &clips[1]);
            assert_eq!(inspect(v, cx, &mut evaluator).0, idle_pose.0);
        });
    });
}

fn enter_skinned_warp(cx: &mut TestAppContext) -> (super::super::Harness, String) {
    use zipzi_core::{Transform, Vec2, WarpTransform};
    let (mut doc, assets) = document_fixture::sample_document_with_parts().unwrap();
    let path = doc.save(&assets.path().join("grid.zipzi")).unwrap().path;
    let model = doc.skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap();
    let mut session = document_fixture::open_fixture(&path).unwrap();
    let uid = || uuid::Uuid::new_v4().to_string();
    let id = uid();
    let bones = vec![uid(), uid()];
    document_fixture::publish_fixture(&mut session, "Grid", |c| {
        for b in &bones {
            c.create_bone(
                Some(mesh.part_id.clone().into()),
                Bone {
                    id: b.clone(),
                    name: b.clone(),
                    parent_id: None,
                    length: 10.,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: Default::default(),
                    ..Default::default()
                },
            )?;
        }
        document_fixture::insert_transform(
            c,
            Transform {
                id: id.clone(),
                part_id: Some(mesh.part_id.clone().into()),
                name: "Hair".into(),
                warp: WarpTransform {
                    rows: 1,
                    columns: 1,
                    quad: true,
                    bezier: None,
                    points: vec![
                        Vec2::new(64., 64.),
                        Vec2::new(192., 64.),
                        Vec2::new(64., 192.),
                        Vec2::new(192., 192.),
                    ],
                },
                ..Default::default()
            },
        )?;
        let mut child = mesh.clone();
        child.parent_id = zipzi_core::SpaceParentId::warp(id.clone());
        for p in &mut child.base_positions {
            p.x = (p.x - 64.) / 128.;
            p.y = (p.y - 64.) / 128.;
        }
        c.replace_mesh(child)?;
        c.edit_warp_binding(
            &id,
            zipzi_contract::kernel_commands::MeshBindingEdit::Bind {
                bones: bones.clone(),
            },
            &Default::default(),
            Default::default(),
            &Default::default(),
        )?;
        c.adjust_mesh_weights(&id, &bones[0], &[(1, 0.5), (2, 0.5), (3, 0.5), (4, 0.5)])
    })
    .unwrap();
    document_fixture::save_fixture(&mut session, &path).unwrap();
    let mut doc = zipzi_editor_core::Document::open(&path).unwrap();
    doc.navigate(ObjectRef::new(ObjectKind::Deformer, &id))
        .unwrap();
    let h = setup_with_document(cx, doc, assets);
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        w.click("tool_bone_weights", cx);
    });
    present_canvas(&h, cx);
    (h, id)
}

#[gpui_kit::test]
fn skinned_warp_bone_isolation_keeps_only_its_artwork(cx: &mut TestAppContext) {
    let (h, id) = enter_skinned_warp(cx);
    h.in_window(cx, |w, cx| {
        let bone = h.editor(cx).bone_weight_controls().unwrap().active;
        w.click("tool_select", cx);
        h.view.update(cx, |v, _| {
            let editor = &mut v.editor;
            let b = editor.primary_viewport_binding().unwrap();
            editor
                .select_workspace_objects(b.document, vec![ObjectRef::new(ObjectKind::Bone, bone)])
                .unwrap();
            editor
                .set_viewport_isolation_display(b, zipzi_editor_core::IsolationDisplay::Hide)
                .unwrap();
            editor.toggle_viewport_isolation(b).unwrap();
            let preview = editor.preview_for(b).unwrap();
            let model = editor.document().unwrap().skeletal_document();
            let frame = preview.canvas.unwrap();
            assert!(frame.geometry.mesh_visible(&model.mesh_order()[0]));
            assert!(!frame.geometry.mesh_visible(&model.mesh_order()[1]));
            assert!(
                frame
                    .geometry
                    .controls
                    .iter()
                    .any(|c| c.object.id == id && c.visible)
            );
            let visible: Vec<_> = preview
                .scene
                .viewport_frame
                .drawables
                .iter()
                .filter(|d| d.visible)
                .map(|d| &d.id)
                .collect();
            assert_eq!(visible, [&model.mesh_order()[0]]);
        });
    });
}

#[gpui_kit::test]
fn skinned_warp_parent_choices_require_unbinding(cx: &mut TestAppContext) {
    let (h, id) = enter_skinned_warp(cx);
    let warp = ObjectRef::new(ObjectKind::Deformer, &id);
    let choices = |doc: &zipzi_editor_core::Document| {
        (crate::properties::provider(warp.kind).choices)(
            doc,
            &warp,
            zipzi_editor_core::property::deformer::PARENT.key,
        )
        .unwrap()
    };
    h.in_window(cx, |w, cx| {
        let bone = h.editor(cx).bone_weight_controls().unwrap().active;
        let locked = choices(h.document(cx));
        assert_eq!(locked.len(), 1);
        assert!(locked[0].value.is_empty());
        assert!(!h.document(cx).supports_bone_parent(&warp));
        w.click("weight-unbind", cx);
        w.render_frame(cx);
        w.within("popup-menu").click(0, cx);
        w.render_frame(cx);
        assert!(h.document(cx).supports_bone_parent(&warp));
        assert!(
            choices(h.document(cx))
                .iter()
                .any(|choice| choice.value == bone)
        );
    });
}

#[gpui_kit::test]
fn skinned_warp_bone_tree_previews_and_selects_the_lattice(cx: &mut TestAppContext) {
    let (h, id) = enter_skinned_warp(cx);
    let (alias, group, bone) = h.in_window(cx, |w, cx| {
        let bone = h.editor(cx).bone_weight_controls().unwrap().active;
        let alias = format!("bone-item-influence:{bone}:{id}");
        let group = format!("bone-item-Group:influences:{bone}");
        h.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        assert!(w.find(alias.clone()).visible());
        w.click("weight-unbind", cx);
        w.render_frame(cx);
        w.within("popup-menu").click(0, cx);
        w.render_frame(cx);
        assert!(
            h.document(cx)
                .skeletal_document()
                .geometry_skinning(&id)
                .is_none()
        );
        assert!(w.try_find(alias.clone()).is_none());
        (alias, group, bone)
    });
    // Let popup dismissal and focus restoration complete before the next key.
    cx.run_until_parked();
    let (alias, group, bone) = h.in_window(cx, |w, cx| {
        w.press("secondary-z", cx);
        w.render_frame(cx);
        assert!(
            h.document(cx)
                .skeletal_document()
                .geometry_skinning(&id)
                .is_some()
        );
        w.click("tool_select", cx);
        w.render_frame(cx);
        w.click("bone-tree-influences", cx);
        w.render_frame(cx);
        w.click(group.clone(), cx);
        w.render_frame(cx);
        w.click(format!("bone-item-Skeletal(Bone):{bone}"), cx);
        w.render_frame(cx);
        (alias, group, bone)
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        let preview = |cx: &App| {
            let view = h.view.read(cx);
            let mut overlay = zipzi_editor_core::OverlaySnapshot::default();
            view.dock
                .as_ref()
                .unwrap()
                .bone_tree
                .read(cx)
                .preview_influence(view, &view.modeling_frame().unwrap().canvas, &mut overlay);
            overlay.weight_triangles.len()
        };
        w.hover(alias.clone(), cx);
        w.render_frame(cx);
        assert_eq!(preview(cx), 2);
        assert_eq!(h.editor(cx).workspace_selection()[0].id, bone);
        w.hover(group, cx);
        w.render_frame(cx);
        assert_eq!(preview(cx), 0);
        w.click(alias, cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).workspace_selection(),
            [ObjectRef::new(ObjectKind::Deformer, &id)]
        );
    });
}

#[gpui_kit::test]
fn skinned_warp_weight_drag_retains_lattice_and_undo(cx: &mut TestAppContext) {
    let (h, id) = enter_skinned_warp(cx);
    for cancel in [true, false] {
        present_canvas(&h, cx);
        let (at, history) = h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let overlay = h.editor(cx).overlay();
            assert_eq!(overlay.weight_pies.len(), 4);
            assert!(w.find("weight-grid").bounds().size.width > px(0.));
            let p = overlay.weight_pies[0].position;
            let at = w.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
            let history = h.document(cx).history_lengths();
            let bounds = w.find("canvas-body").bounds();
            assert!(bounds.contains(&at), "{at:?} outside {bounds:?}");
            press(w, at, cx);
            assert!(
                h.editor(cx).gesture_active(),
                "press at {at:?} {bounds:?} cancel {cancel} error {:?}",
                h.view.read(cx).feedback.error
            );
            assert_eq!(h.editor(cx).bone_weight_controls().unwrap().selected, 1);
            (at, history)
        });
        for dy in [8., 16.] {
            h.in_window(cx, |w, cx| {
                let trace = zipzi_core::benchmark::Capture::start();
                slide(w, at - point(px(0.), px(dy)), false, cx);
                let work = trace.finish();
                if dy == 16. {
                    assert!(work.get("core.validate_document").is_none(), "{work:?}");
                    assert!(work.get("core.prepare_evaluation").is_none(), "{work:?}");
                }
                assert!(work.get("editor.object_index_build").is_none(), "{work:?}");
                assert_eq!(
                    work.get("core.freeze_candidate").map(|x| x.calls),
                    Some(1),
                    "cancel {cancel} dy {dy} feedback {:?} active {} {work:?}",
                    h.view.read(cx).feedback.error,
                    h.editor(cx).gesture_active()
                );
            });
            present_canvas(&h, cx);
            h.view.read_with(cx, |v, _| {
                assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
                let controls = v.editor.bone_weight_controls().unwrap();
                assert!((controls.uniform.unwrap() - (0.5 + dy / 100.)).abs() < 0.0001);
                assert_eq!(v.editor.overlay().weight_pies.len(), 4);
                assert_eq!(v.editor.document().unwrap().history_lengths(), history);
            });
        }
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, at - point(px(0.), px(16.)), cx);
        });
        h.view.update(cx, |v, _| {
            if !cancel {
                v.editor.execute(EditorCommand::Undo).unwrap();
            }
            let d = v.editor.document().unwrap();
            assert_eq!(history.0, d.history_lengths().0);
            assert_eq!(
                d.skeletal_document()
                    .geometry_skinning(&id)
                    .unwrap()
                    .vertices[0]
                    .influences[0]
                    .bind
                    .weight,
                0.5
            );
        });
    }
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click("weight-unbind", cx);
        w.render_frame(cx);
        w.within("popup-menu").click(0, cx);
        assert!(
            h.document(cx)
                .skeletal_document()
                .geometry_skinning(&id)
                .is_none()
        );
    });
}

#[gpui_kit::test]
fn skinned_warp_select_all_covers_every_point_and_allows_auto(cx: &mut TestAppContext) {
    let (h, _) = enter_skinned_warp(cx);

    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        h.view.update(cx, |v, _| {
            v.editor
                .dispatch(v.editor.command(zipzi_editor_core::CommandId::SelectAll))
                .unwrap();
            let overlay = v.editor.overlay();
            assert_eq!(overlay.weight_pies.len(), 4);
            let selected = overlay.weight_pies.iter().filter(|p| p.selected).count();
            let result = v.editor.execute(EditorCommand::AutoBoneWeights);
            assert_eq!(selected, 4, "Auto returned {result:?}");
            result.unwrap();
        });
    });
}

#[gpui_kit::test]
fn weight_toolbar_follow_is_single_choice_and_skin_is_multiple(cx: &mut TestAppContext) {
    let (h, mesh, _, bones) = enter_with_mesh(true, cx);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        w.click("binding-follow", cx);
        w.render_frame(cx);
        assert!(h.editor(cx).picking_bone_follow());
        w.click(format!("bone-item-Skeletal(Bone):{}", bones[2]), cx);
        w.render_frame(cx);
        assert!(h.editor(cx).bone_follow_move().is_none());
        assert_eq!(w.find("weight-bind").disabled(), Some(true));
        for bone in &bones[..2] {
            w.click(format!("bone-item-Skeletal(Bone):{bone}"), cx);
            w.render_frame(cx);
            assert_eq!(
                h.editor(cx).picked_binding_bones(),
                std::slice::from_ref(bone)
            );
        }
        let request = h.editor(cx).bone_follow_move().unwrap();
        assert_eq!(request.sources[0].id, mesh.id);
        assert_eq!(request.target.unwrap().id, bones[1]);
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(!h.editor(cx).picking_weight_bones());
        assert_eq!(
            h.document(cx)
                .skeletal_document()
                .mesh(&mesh.id)
                .unwrap()
                .parent(),
            bones[2]
        );
        assert!(w.try_find("binding-follow").is_none());
        w.click("tool_bone_weights", cx);
        w.render_frame(cx);
        w.click("weight-bind", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(1));
        w.click(format!("bone-item-Skeletal(Bone):{}", bones[0]), cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(2));
        w.click("weight-bind", cx);
        w.render_frame(cx);
        assert!(
            h.document(cx)
                .skeletal_document()
                .geometry_skinning(&mesh.id)
                .is_some()
        );
        assert!(w.find("weight-bone").visible());
    });
}

#[gpui_kit::test]
fn warp_follow_reviews_before_publish_and_undo(cx: &mut TestAppContext) {
    let (h, id) = enter_skinned_warp(cx);
    let bone = h
        .view
        .read_with(cx, |v, _| v.editor.bone_weight_controls().unwrap().active);
    h.in_window(cx, |w, cx| {
        assert!(w.find("weight-bone").visible());
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        w.click("weight-unbind", cx);
        w.render_frame(cx);
        w.within("popup-menu").click(0, cx);
        w.render_frame(cx);
        w.click("binding-follow", cx);
        w.render_frame(cx);
        w.click(format!("bone-item-Skeletal(Bone):{bone}"), cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(1));
        w.click("weight-bind", cx);
        assert!(
            h.document(cx)
                .skeletal_document()
                .transform(&id)
                .unwrap()
                .parent_id
                .is_none()
        );
    });
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click("reparent-submit", cx);
        w.render_frame(cx);
        assert_eq!(
            h.document(cx)
                .skeletal_document()
                .transform(&id)
                .unwrap()
                .parent(),
            bone
        );
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        assert!(
            h.document(cx)
                .skeletal_document()
                .transform(&id)
                .unwrap()
                .parent_id
                .is_none()
        );
    });
}

#[gpui_kit::test]
fn inherited_binding_opens_parent_weights_without_skinning_child(cx: &mut TestAppContext) {
    let (h, id) = enter_skinned_warp(cx);
    h.in_window(cx, |w, cx| {
        let model = h.document(cx).skeletal_document();
        let child = model
            .mesh_order()
            .iter()
            .find(|m| model.mesh(m).unwrap().parent() == id)
            .unwrap();
        w.click("tool_select", cx);
        w.render_frame(cx);
        w.click(format!("parts-item-Mesh:{child}"), cx);
        w.render_frame(cx);
        assert!(w.try_find("binding-parent").is_none());
        w.click("tool_bone_weights", cx);
        w.render_frame(cx);
        assert!(w.find("weight-bind").visible());
        w.click("binding-parent", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_edit_target().unwrap().0, id);
        assert!(
            h.document(cx)
                .skeletal_document()
                .geometry_skinning(child)
                .is_none()
        );
    });
}

#[gpui_kit::test]
fn mesh_unbind_requires_confirmation_and_preserves_parent_on_undo(cx: &mut TestAppContext) {
    let (h, mesh, ..) = enter_with_mesh(false, cx);
    let original = h.in_window(cx, |w, cx| {
        let before = h.document(cx).skeletal_document();
        let original = before.mesh(&mesh.id).unwrap();
        assert!(original.skinning.is_some());
        w.click("weight-unbind", cx);
        w.render_frame(cx);
        assert_eq!(
            h.document(cx).skeletal_document().mesh(&mesh.id),
            Some(original)
        );
        w.within("popup-menu").click(0, cx);
        w.render_frame(cx);
        let mut expected = original.clone();
        expected.skinning = None;
        assert_eq!(
            h.document(cx).skeletal_document().mesh(&mesh.id),
            Some(&expected)
        );
        assert!(w.find("weight-bind").visible());
        original.clone()
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.press("secondary-z", cx);
        w.render_frame(cx);
        assert_eq!(
            h.document(cx).skeletal_document().mesh(&mesh.id),
            Some(&original)
        );
    });
}

#[gpui_kit::test]
fn binding_child_warns_about_shared_parent_bone(cx: &mut TestAppContext) {
    let (h, id) = enter_skinned_warp(cx);
    let (child, other) = h.in_window(cx, |w, cx| {
        let bone = h.editor(cx).bone_weight_controls().unwrap().active;
        let model = h.document(cx).skeletal_document();
        let child = model
            .mesh_order()
            .iter()
            .find(|m| model.mesh(m).unwrap().parent() == id)
            .unwrap();
        w.click(format!("parts-item-Mesh:{child}"), cx);
        w.render_frame(cx);
        w.click("weight-bind", cx);
        w.render_frame(cx);
        assert!(w.try_find("binding-overlap").is_none());
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        w.click(format!("bone-item-Skeletal(Bone):{bone}"), cx);
        w.render_frame(cx);
        assert!(w.find("binding-overlap").visible());
        w.click("weight-bind", cx);
        w.render_frame(cx);
        assert!(w.try_find("binding-overlap").is_none());
        let other = model.bone_order().iter().find(|id| **id != bone).unwrap();
        w.click(format!("bone-item-Skeletal(Bone):{other}"), cx);
        w.render_frame(cx);
        assert!(w.find("binding-overlap").visible());
        assert!(
            !h.document(cx)
                .skeletal_document()
                .geometry_skinning(&child)
                .unwrap()
                .references_bone(&other)
        );
        (child.clone(), other.clone())
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.click("weight-add", cx);
        w.render_frame(cx);
        let p = h.editor(cx).overlay().weight_pies[0].position;
        let at = w.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
        press(w, at, cx);
        let end = at + point(px(8.), px(0.));
        slide(w, end, false, cx);
        release(w, end, cx);
        w.render_frame(cx);
        assert!(
            h.document(cx)
                .skeletal_document()
                .geometry_skinning(&child)
                .unwrap()
                .references_bone(&other)
        );
        assert!(w.try_find("binding-overlap").is_none());
    });
}

#[gpui_kit::test]
fn skin_preview_can_return_to_picking_and_commit_the_displayed_weights(cx: &mut TestAppContext) {
    let (h, mesh, _, bones) = enter_with_mesh(true, cx);
    let initial = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().skeletal_document());
    h.in_window(cx, |w, cx| {
        w.click("weight-bind", cx);
        w.render_frame(cx);
        w.click("binding-preview", cx);
        assert!(h.editor(cx).previewing_skin_binding());
    });
    present_canvas(&h, cx);
    let rest = h.in_window(cx, |w, cx| {
        let rest = h.editor(cx).overlay().weight_pies[0].position;
        assert!(w.find("binding-back").visible());
        for id in ["binding-left", "binding-rest", "binding-right"] {
            assert!(w.try_find(id).is_none());
        }
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
        assert_eq!(
            h.document(cx).skeletal_document().mesh(&mesh.id),
            initial.mesh(&mesh.id)
        );
        w.click("binding-back", cx);
        w.render_frame(cx);
        assert!(!h.editor(cx).previewing_skin_binding());
        assert_eq!(h.editor(cx).weight_binding_count(), Some(1));
        w.click("binding-preview", cx);
        w.render_frame(cx);
        w.click("weight-bind", cx);
        rest
    });
    present_canvas(&h, cx);
    h.in_window(cx, |_, cx| {
        let model = h.document(cx).skeletal_document();
        assert_eq!(model.bone(&bones[2]), initial.bone(&bones[2]));
        assert!(model.geometry_skinning(&mesh.id).is_some());
        assert_eq!(h.editor(cx).overlay().weight_pies[0].position, rest);
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
    });
}

#[gpui_kit::test]
fn warp_binding_preview_escape_drops_preview_without_history(cx: &mut TestAppContext) {
    let (h, id) = enter_skinned_warp(cx);
    h.in_window(cx, |w, cx| {
        let bone = h.editor(cx).bone_weight_controls().unwrap().active;
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx)
        });
        w.render_frame(cx);
        w.click("weight-unbind", cx);
        w.render_frame(cx);
        w.within("popup-menu").click(0, cx);
        w.render_frame(cx);
        w.click("weight-bind", cx);
        w.render_frame(cx);
        w.click(format!("bone-item-Skeletal(Bone):{bone}"), cx);
        w.render_frame(cx);
        w.click("binding-preview", cx);
        w.render_frame(cx);
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        assert_eq!(h.editor(cx).overlay().weight_pies.len(), 4);
        assert!(h.editor(cx).previewing_skin_binding());
        w.press("escape", cx);
        assert!(!h.editor(cx).previewing_skin_binding());
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        assert!(
            h.document(cx)
                .skeletal_document()
                .geometry_skinning(&id)
                .is_none()
        );
    });
    present_canvas(&h, cx);
    h.in_window(cx, |_, cx| {
        assert!(h.editor(cx).overlay().weight_pies.is_empty())
    });
}

#[gpui_kit::test]
fn switching_tools_discards_the_binding_preview(cx: &mut TestAppContext) {
    let (h, mesh, ..) = enter_with_mesh(true, cx);
    h.in_window(cx, |w, cx| {
        w.click("weight-bind", cx);
        w.render_frame(cx);
        w.click("binding-preview", cx);
        w.render_frame(cx);
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        assert!(h.editor(cx).previewing_skin_binding());
        w.click("tool_select", cx);
        assert!(!h.editor(cx).picking_weight_bones());
    });
    present_canvas(&h, cx);
    h.in_window(cx, |_, cx| {
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
        assert!(
            h.document(cx)
                .skeletal_document()
                .geometry_skinning(&mesh.id)
                .is_none()
        );
        assert!(h.editor(cx).overlay().weight_pies.is_empty());
    });
}

#[gpui_kit::test]
fn delayed_bone_can_follow_but_cannot_bind_until_it_leaves_the_warp(cx: &mut TestAppContext) {
    use zipzi_core::{SpaceParentId, Transform, Vec2, WarpTransform};
    let (mut doc, assets) = document_fixture::sample_document_with_parts().unwrap();
    let path = doc
        .save(&assets.path().join("restricted.zipzi"))
        .unwrap()
        .path;
    let model = doc.skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap();
    let object = ObjectRef::new(ObjectKind::Mesh, &mesh.id);
    let mut session = document_fixture::open_fixture(&path).unwrap();
    let warp = uuid::Uuid::new_v4().to_string();
    let pivot = ObjectRef::new(ObjectKind::Bone, uuid::Uuid::new_v4().to_string());
    document_fixture::publish_fixture(&mut session, "Delayed bone", |c| {
        document_fixture::insert_transform(
            c,
            Transform {
                id: warp.clone(),
                part_id: Some(mesh.part_id.clone().into()),
                name: "Head".into(),
                warp: WarpTransform {
                    rows: 1,
                    columns: 1,
                    quad: true,
                    bezier: None,
                    points: vec![
                        Vec2::new(0., 0.),
                        Vec2::new(200., 0.),
                        Vec2::new(0., 200.),
                        Vec2::new(200., 200.),
                    ],
                },
                ..Default::default()
            },
        )?;
        c.create_bone(
            None,
            Bone {
                id: pivot.id.clone(),
                name: "Pivot".into(),
                parent_id: SpaceParentId::warp(warp.clone()),
                setup: BoneLocal {
                    x: 0.5,
                    y: 0.5,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
    })
    .unwrap();
    document_fixture::save_fixture(&mut session, &path).unwrap();
    let mut doc = zipzi_editor_core::Document::open(&path).unwrap();
    doc.navigate(object.clone()).unwrap();
    let h = setup_with_document(cx, doc, assets);
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        w.click("tool_bone_weights", cx);
        w.render_frame(cx);
        assert_eq!(w.find("weight-bind").disabled(), Some(true));
        assert_ne!(w.find("binding-follow").disabled(), Some(true));
        assert!(!h.editor(cx).can_bind_selected_mesh());
        let model = h.document(cx).skeletal_document();
        assert!(!model.is_solver_bone(&pivot.id));
        assert!(
            !h.document(cx)
                .can_start_bone_follow(&ObjectRef::new(ObjectKind::Deformer, &warp))
        );
        w.click("binding-follow", cx);
        w.render_frame(cx);
        assert!(h.editor(cx).picking_bone_follow());
        w.press("escape", cx);
        w.click("tool_select", cx);
    });
    h.view.update(cx, |v, cx| {
        let doc = v.editor.document().unwrap();
        let plan = doc.plan_bone_reparent(pivot.clone(), None).unwrap();
        v.editor
            .execute_bone_reparent(v.editor.active_id().unwrap(), &plan)
            .unwrap();
        v.editor
            .execute(EditorCommand::SelectObject(object.clone()))
            .unwrap();
        cx.notify();
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.click("tool_bone_weights", cx);
        w.render_frame(cx);
        assert!(h.editor(cx).can_bind_selected_mesh());
        assert_ne!(w.find("weight-bind").disabled(), Some(true));
        assert!(h.document(cx).skeletal_document().is_solver_bone(&pivot.id));
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            cx.notify();
        });
        w.render_frame(cx);
        assert!(!h.document(cx).can_bind_skin(&object));
        assert!(!h.document(cx).skeletal_document().is_solver_bone(&pivot.id));
    });
}
