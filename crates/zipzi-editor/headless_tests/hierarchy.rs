use super::setup;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;

#[test]
fn track_icons_match_the_hierarchy_for_scene_objects() {
    use zipzi_editor_core::{Document, TreeNode, TreeNodeKind};
    fn check(doc: &Document, nodes: &[TreeNode], seen: &mut Vec<TreeNodeKind>) {
        for node in nodes {
            if let Some(object) = node.reference() {
                let icon = doc.tree_icon_node(&object).unwrap();
                assert_eq!(icon.kind, node.kind);
                assert_eq!(icon.offscreen, node.offscreen);
                assert_eq!(icon.region, node.region);
                assert_eq!(icon.display_color, node.display_color);
                assert_eq!(icon.bone_icon, node.bone_icon);
                seen.push(node.kind);
            }
            check(doc, &node.children, seen);
        }
    }
    let (doc, _assets) = super::document_fixture::sample_document_with_scene_objects().unwrap();
    let mut seen = Vec::new();
    check(&doc, &doc.part_tree(), &mut seen);
    check(&doc, &doc.deformer_tree(), &mut seen);
    for kind in [
        TreeNodeKind::RotationDeformer,
        TreeNodeKind::WarpDeformer,
        TreeNodeKind::Mesh,
        TreeNodeKind::Part,
    ] {
        assert!(seen.contains(&kind), "{kind:?}");
    }
}

#[gpui_kit::test]
fn local_project_tree_buttons_timing(cx: &mut TestAppContext) {
    let Some(path) = std::env::var_os("ZIPZI_TREE_STATE_PROJECT") else {
        eprintln!("SKIP: set ZIPZI_TREE_STATE_PROJECT to inspect a local project");
        return;
    };
    let document = zipzi_editor_core::Document::open(std::path::Path::new(&path)).unwrap();
    let selection = document.context().selections.clone();
    let objects: Vec<_> = document
        .part_tree()
        .iter()
        .filter_map(|node| node.reference())
        .collect();
    let harness = super::setup_with_document(cx, document, tempfile::tempdir().unwrap());
    harness.in_window(cx, |window, cx| {
        let target = objects
            .iter()
            .find(|object| {
                window
                    .try_find(format!("parts-vis-{}", object.id))
                    .is_some()
            })
            .expect("visible root row");
        let original = harness.view.read_with(cx, |view, _| {
            view.editor
                .document()
                .unwrap()
                .object_state(target)
                .explicit
        });
        for lock in [false, true] {
            for active in [true, false] {
                let start = std::time::Instant::now();
                window.click(
                    format!("parts-{}-{}", if lock { "lock" } else { "vis" }, target.id),
                    cx,
                );
                window.render_frame(cx);
                eprintln!(
                    "tree button lock={lock} active={active}: {:?}",
                    start.elapsed()
                );
                harness.view.read_with(cx, |view, _| {
                    assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                    let doc = view.editor.document().unwrap();
                    let state = doc.object_state(target).explicit;
                    assert_eq!(state.locked, original.locked ^ (lock && active));
                    assert_eq!(
                        state.hidden_in_editor,
                        original.hidden_in_editor ^ (!lock && active)
                    );
                    assert_eq!(doc.context().selections, selection);
                });
            }
        }
    });
}

#[gpui_kit::test]
fn tree_guides_use_parent_and_child_display_colors(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{Hsla, Window, point, px, solid_background};
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef, property::display_color};

    let (mut doc, assets) = super::document_fixture::sample_document_with_scene_objects().unwrap();
    let part = super::document_fixture::object(ObjectKind::Part, 101);
    let rotation = super::document_fixture::object(ObjectKind::Deformer, 501);
    let mesh = ObjectRef::new(ObjectKind::Mesh, &doc.layers()[0].id);
    let part_color = [241, 139, 24];
    let rotation_color = [104, 111, 245];
    let mesh_color = [28, 193, 127];
    for (object, color) in [(&part, part_color), (&mesh, mesh_color)] {
        doc.set_object_property(object, display_color::PATH, serde_json::json!(color))
            .unwrap();
    }
    doc.navigate(mesh.clone()).unwrap();
    let h = super::setup_with_document(cx, doc, assets);
    cx.update(|cx| {
        cx.global_mut::<crate::settings::Settings>()
            .set_object_color(
                crate::theme::ObjectColorKind::Rotation,
                Some(rotation_color),
            )
            .unwrap();
    });
    let assert_lines = |window: &mut Window, mesh_color| {
        let background =
            |color| solid_background(Hsla::from(crate::theme::rgb8(color)).opacity(0.8));
        let quads = window.painted_quads();
        let scale = window.scale_factor();
        for (prefix, parent, parent_color) in [
            ("parts", format!("Part:{}", part.id), part_color),
            (
                "deformer",
                format!("RotationDeformer:{}", rotation.id),
                rotation_color,
            ),
        ] {
            let tree = window.within(format!("{prefix}-tree-panel"));
            let parent = tree.find(format!("tree-expand-{parent}")).bounds().center();
            let child = tree
                .find(format!("tree-expand-Mesh:{}", mesh.id))
                .bounds()
                .center();
            let spine = point(parent.x + px(0.5), child.y - px(2.)).scale(scale);
            let elbow = point((parent.x + child.x) / 2., child.y + px(0.5)).scale(scale);
            assert!(
                quads.iter().any(|quad| {
                    quad.background == background(parent_color) && quad.bounds.contains(&spine)
                }),
                "{prefix} uses the parent's color for the vertical connector"
            );
            assert!(
                quads.iter().any(|quad| {
                    quad.background == background(mesh_color) && quad.bounds.contains(&elbow)
                }),
                "{prefix} uses the child's color for the horizontal connector"
            );
        }
    };
    h.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert_lines(window, mesh_color);
    });

    let field = "property-color-display_color";
    super::properties::show(&h, field, cx);
    for commit in [false, true] {
        let track = h.in_window(cx, |window, cx| {
            window.click(field, cx);
            window.render_frame(cx);
            let track = window.find("color-picker-sv").bounds();
            press(window, track.center(), cx);
            track
        });
        let position = |x| point(track.left() + track.size.width * x, track.center().y);
        let mut previous = mesh_color;
        for x in [0.39, 0.51] {
            h.in_window(cx, |window, cx| {
                slide(window, position(x), false, cx);
            });
            cx.run_until_parked();
            h.in_window(cx, |window, cx| {
                window.render_frame(cx);
                let color = h.document(cx).display_color(&mesh).unwrap();
                assert_ne!(color, previous);
                assert_lines(window, color);
                previous = color;
            });
        }
        h.in_window(cx, |window, cx| {
            release(window, position(0.51), cx);
            if commit {
                window.click(field, cx);
            } else {
                window.press("escape", cx);
            }
        });
        cx.run_until_parked();
        h.in_window(cx, |window, cx| {
            window.render_frame(cx);
            assert_lines(window, if commit { previous } else { mesh_color });
        });
    }
    h.in_window(cx, |window, cx| {
        h.view.update(cx, |view, cx| {
            view.editor.execute(EditorCommand::Undo).unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        assert_lines(window, mesh_color);
    });
}

#[gpui_kit::test]
fn titlebar_fold_and_unfold_all_preserve_document_and_independent_tree_states(
    cx: &mut TestAppContext,
) {
    let (document, assets) = super::document_fixture::sample_document_with_scene_objects().unwrap();
    let meshes: Vec<_> = document
        .layers()
        .iter()
        .map(|layer| layer.id.clone())
        .collect();
    let selection = document.context().selections.clone();
    let history = document.history_lengths();
    let harness = super::setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        for prefix in ["parts", "deformer"] {
            let other = if prefix == "parts" {
                "deformer"
            } else {
                "parts"
            };
            let toggle = format!("{prefix}-tree-toggle-expansion");
            assert!(window.try_find(format!("{prefix}-tree-fold-all")).is_none());
            assert!(
                window
                    .try_find(format!("{prefix}-tree-unfold-all"))
                    .is_none()
            );
            let (kind, id) = if prefix == "parts" {
                ("Part", 101)
            } else {
                ("RotationDeformer", 501)
            };
            window.within(format!("{prefix}-tree-panel")).click(
                format!("tree-expand-{kind}:{}", uuid::Uuid::from_u128(id)),
                cx,
            );
            assert!(
                window
                    .try_find(format!("{prefix}-item-Mesh:{}", meshes[0]))
                    .is_none()
            );
            window.click(toggle.clone(), cx);
            assert!(
                window
                    .find(format!("{prefix}-item-Mesh:{}", meshes[0]))
                    .visible()
            );
            window.click(toggle.clone(), cx);
            for mesh in &meshes {
                assert!(
                    window
                        .try_find(format!("{prefix}-item-Mesh:{mesh}"))
                        .is_none()
                );
                assert!(window.find(format!("{other}-item-Mesh:{mesh}")).visible());
            }
            window.click(toggle, cx);
            for mesh in &meshes {
                assert!(window.find(format!("{prefix}-item-Mesh:{mesh}")).visible());
            }
        }
        window.click("parts-tree-toggle-expansion", cx);
        window.click("parts-tree-search", cx);
        window.input("Face", cx);
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find(format!("parts-item-Mesh:{}", meshes[0]))
                .visible()
        );
        window.click("parts-tree-toggle-expansion", cx);
        assert!(
            window
                .try_find(format!("parts-item-Mesh:{}", meshes[0]))
                .is_none()
        );
        window.click("parts-tree-toggle-expansion", cx);
        assert!(
            window
                .find(format!("parts-item-Mesh:{}", meshes[0]))
                .visible()
        );
        window.click("parts-tree-clear", cx);
        assert!(
            window
                .try_find(format!("parts-item-Mesh:{}", meshes[0]))
                .is_none()
        );
        window.click("parts-tree-toggle-expansion", cx);
        harness.view.read_with(cx, |view, _| {
            let document = view.editor.document().unwrap();
            assert_eq!(document.context().selections, selection);
            assert_eq!(document.history_lengths(), history);
        });
    });
}

#[gpui_kit::test]
fn tree_search_keeps_ungrouped_objects_at_root_and_clear_restores_rows(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let (diamond, second, selection, revision) = harness.view.read_with(cx, |view, _| {
        let layers = view.editor.layers();
        (
            layers
                .iter()
                .find(|layer| layer.name == "Diamond")
                .unwrap()
                .id
                .clone(),
            layers
                .iter()
                .find(|layer| layer.name == "Second")
                .unwrap()
                .id
                .clone(),
            view.editor.document().unwrap().context().selections.clone(),
            view.editor.tree_revision(),
        )
    });
    harness.in_window(cx, |window, cx| {
        assert!(window.try_find("tree-expand-Group:unowned").is_none());
        assert!(window.find(format!("parts-item-Mesh:{second}")).visible());
        window.click("parts-tree-search", cx);
        window.input("sEcOnD", cx);
    });
    harness.in_window(cx, |window, cx| {
        assert!(window.find(format!("parts-item-Mesh:{second}")).visible());
        assert!(
            window
                .try_find(format!("parts-item-Mesh:{diamond}"))
                .is_none()
        );
        assert!(window.find("parts-tree-search").focused().unwrap());
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor.document().unwrap().context().selections,
                selection
            );
            assert_eq!(view.editor.tree_revision(), revision);
        });
        window.click("parts-tree-clear", cx);
        assert_eq!(window.find("parts-tree-search").value(), Some(""));
        assert!(window.try_find("tree-expand-Group:unowned").is_none());
        assert!(window.find(format!("parts-item-Mesh:{diamond}")).visible());
        assert!(window.find(format!("parts-item-Mesh:{second}")).visible());
    });
}

#[gpui_kit::test]
fn tree_type_filter_keeps_popover_open_and_empty_results_keep_selection(cx: &mut TestAppContext) {
    use zipzi_editor_core::PanelKind;

    let harness = setup(cx);
    let selection = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().context().selections.clone()
    });
    harness.in_window(cx, |window, cx| {
        for (prefix, panel) in [
            ("parts", PanelKind::PartsTree),
            ("deformer", PanelKind::Deformers),
        ] {
            harness.view.update(cx, |view, cx| {
                view.dock.as_ref().unwrap().show(panel, None, window, cx);
            });
            window.render_frame(cx);
            let search = format!("{prefix}-tree-search");
            let empty = format!("{prefix}-tree-empty");
            window.click(search.clone(), cx);
            window.input("second", cx);
            window.click(format!("{prefix}-tree-filter"), cx);
            assert_eq!(window.find("tree-kind-Mesh").checked(), Some(true));
            window.click("tree-kind-WarpDeformer", cx);
            assert!(window.try_find(empty.clone()).is_none());

            window.click("tree-no-types", cx);
            for kind in ["Mesh", "WarpDeformer", "Skeletal(Bone)"] {
                assert_eq!(
                    window.find(format!("tree-kind-{kind}")).checked(),
                    Some(false)
                );
            }
            assert!(window.find(empty.clone()).visible());

            window.click("tree-kind-Mesh", cx);
            assert!(window.try_find(empty).is_none());
            assert_eq!(window.find("tree-kind-WarpDeformer").checked(), Some(false));
            window.click("tree-all-types", cx);
            assert_eq!(window.find("tree-kind-Mesh").checked(), Some(true));
            assert_eq!(window.find("tree-kind-WarpDeformer").checked(), Some(true));
            assert_eq!(window.find(search).value(), Some("second"));
            window.press("escape", cx);
            assert!(window.try_find("tree-kind-Mesh").is_none());
        }
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor.document().unwrap().context().selections,
                selection
            );
        });
    });
}

#[gpui_kit::test]
fn tree_conditions_are_independent_between_panels_and_restored_per_document(
    cx: &mut TestAppContext,
) {
    let harness = setup(cx);
    let original = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id().unwrap());
    harness.in_window(cx, |window, cx| {
        window.click("parts-tree-search", cx);
        window.input("second", cx);
        window.click("parts-tree-filter", cx);
        window.click("tree-kind-Part", cx);
        window.press("escape", cx);
        harness.view.update(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let panel = gpui_kit::component::dock::PanelId::from(dock.deformer_tree.entity_id());
            dock.area
                .update(cx, |area, cx| area.select_panel(panel, window, cx));
        });
        window.render_frame(cx);
        assert_eq!(window.find("deformer-tree-search").value(), Some(""));
        window.click("deformer-tree-search", cx);
        window.input("diamond", cx);
        assert_eq!(window.find("parts-tree-search").value(), Some("second"));
        window.click("parts-tree-filter", cx);
    });
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor.new_document().unwrap();
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find("parts-tree-search").value(), Some(""));
        assert_eq!(window.find("deformer-tree-search").value(), Some(""));
        assert!(window.try_find("tree-kind-Mesh").is_none());
    });
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor.activate(original).unwrap();
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find("parts-tree-search").value(), Some("second"));
        assert_eq!(window.find("deformer-tree-search").value(), Some("diamond"));
        window.click("parts-tree-filter", cx);
        assert_eq!(window.find("tree-kind-Part").checked(), Some(false));
        assert_eq!(window.find("tree-kind-Mesh").checked(), Some(true));
        window.press("escape", cx);
        window.click("parts-tree-clear", cx);
        assert_eq!(window.find("deformer-tree-search").value(), Some("diamond"));
        window.click("parts-tree-filter", cx);
        assert_eq!(window.find("tree-kind-Part").checked(), Some(true));
    });
}

#[gpui_kit::test]
fn visibility_eye_updates_its_row_without_changing_selection(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let (selected_id, second_id) = harness.view.read_with(cx, |view, _| {
        (
            view.editor.selected_layer().unwrap().id,
            view.editor
                .layers()
                .into_iter()
                .find(|layer| layer.name == "Second")
                .unwrap()
                .id,
        )
    });
    harness.in_window(cx, |window, cx| {
        window.click(format!("parts-vis-{second_id}"), cx);
        harness.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.selected_layer().unwrap().id, selected_id);
            assert!(view.editor.selected_layer().unwrap().visible);
            assert!(
                !view
                    .editor
                    .layers()
                    .into_iter()
                    .find(|layer| layer.id == second_id)
                    .unwrap()
                    .visible
            );
        });
        harness.view.update(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let panel = gpui_kit::component::dock::PanelId::from(dock.deformer_tree.entity_id());
            dock.area
                .update(cx, |area, cx| area.select_panel(panel, window, cx));
        });
        window.render_frame(cx);
        window.click(format!("deformer-vis-{second_id}"), cx);
        harness.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.selected_layer().unwrap().id, selected_id);
            assert!(
                view.editor
                    .layers()
                    .iter()
                    .find(|layer| layer.id == second_id)
                    .unwrap()
                    .visible
            );
        });
    });
}

#[gpui_kit::test]
fn visibility_eyes_toggle_all_scene_object_kinds_without_changing_selection(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (doc, assets) = super::document_fixture::sample_document_with_scene_objects().unwrap();
    let mesh = doc.layers()[0].id.clone();
    let selection = doc.context().selections.clone();
    let harness = super::setup_with_document(cx, doc, assets);
    for target in [
        ObjectRef::new(ObjectKind::Part, uuid::Uuid::from_u128(101).to_string()),
        ObjectRef::new(ObjectKind::Deformer, uuid::Uuid::from_u128(501).to_string()),
        ObjectRef::new(ObjectKind::Deformer, uuid::Uuid::from_u128(502).to_string()),
        ObjectRef::new(ObjectKind::Mesh, mesh),
    ] {
        harness.in_window(cx, |window, cx| {
            for expected in [false, true] {
                window.click(format!("parts-vis-{}", target.id), cx);
                harness.view.read_with(cx, |view, _| {
                    assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                    let doc = view.editor.document().unwrap();
                    assert_eq!(doc.object_state(&target).visible(), expected);
                    assert_eq!(doc.object_index().get(&target).unwrap().enabled, Some(true));
                    assert_eq!(doc.context().selections, selection);
                });
            }
        });
    }
}

#[gpui_kit::test]
fn deformer_tree_controls_inherit_to_descendants_and_sync_with_part_tree(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};
    let (doc, assets) = super::document_fixture::sample_document_with_scene_objects().unwrap();
    let parent = ObjectRef::new(ObjectKind::Deformer, uuid::Uuid::from_u128(501).to_string());
    let child = ObjectRef::new(ObjectKind::Deformer, uuid::Uuid::from_u128(502).to_string());
    let mesh = ObjectRef::new(ObjectKind::Mesh, doc.layers()[1].id.clone());
    let selection = doc.context().selections.clone();
    let harness = super::setup_with_document(cx, doc, assets);
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let panel = gpui_kit::component::dock::PanelId::from(dock.deformer_tree.entity_id());
            dock.area
                .update(cx, |area, cx| area.select_panel(panel, window, cx));
        });
        window.render_frame(cx);
        window.hover(format!("deformer-item-RotationDeformer:{}", parent.id), cx);
        window.click(format!("deformer-lock-{}", parent.id), cx);
        window.click(format!("deformer-vis-{}", parent.id), cx);
        harness.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert!(doc.object_state_index().state(&parent).explicit.locked);
            assert!(!doc.deformer_controls_visible(&parent.id));
            for descendant in [&child, &mesh] {
                let state = doc.object_state(descendant);
                assert_eq!(state.locked_by, [parent.clone()]);
                assert_eq!(state.hidden_by, [parent.clone()]);
                assert!(!state.explicit.locked && !state.explicit.hidden_in_editor);
            }
            assert_eq!(doc.context().selections, selection);
        });
        window.hover(format!("deformer-item-WarpDeformer:{}", child.id), cx);
        window.click(format!("deformer-lock-{}", child.id), cx);
        assert!(
            window
                .find(format!("locate-state-source-{}", parent.id))
                .visible()
        );
        window.click(format!("change-state-source-{}", parent.id), cx);
        harness.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert!(!doc.object_state(&child).locked());
            assert!(!doc.object_state(&mesh).locked());
        });
        harness.view.update(cx, |view, cx| {
            view.editor.execute(EditorCommand::Undo).unwrap();
            let dock = view.dock.as_ref().unwrap();
            let panel = gpui_kit::component::dock::PanelId::from(dock.part_tree.entity_id());
            dock.area
                .update(cx, |area, cx| area.select_panel(panel, window, cx));
            cx.notify();
        });
        window.render_frame(cx);
        window.click(format!("parts-vis-{}", mesh.id), cx);
        assert!(
            window
                .find(format!("locate-state-source-{}", parent.id))
                .visible()
        );
        window.click(format!("change-state-source-{}", parent.id), cx);
        window.click(format!("parts-lock-{}", parent.id), cx);
        harness.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert!(view.feedback.error.is_none());
            for object in [&parent, &child, &mesh] {
                let state = doc.object_state(object);
                assert!(state.visible() && !state.locked());
            }
            assert_eq!(doc.context().selections, selection);
        });
    });
}

#[gpui_kit::test]
fn default_layout_has_independent_document_panels(cx: &mut TestAppContext) {
    let harness = setup(cx);
    harness.view.read_with(cx, |view, cx| {
        let dock = view.dock.as_ref().unwrap();
        let layout = dock.area.read(cx).dump(cx);
        assert_eq!(layout.version, Some(6));
        let columns = &layout.center.children;
        assert_eq!(columns.len(), 3);
        assert_eq!(
            columns[0].children[1]
                .children
                .iter()
                .map(|p| p.panel_name.as_str())
                .collect::<Vec<_>>(),
            ["PartsTree", "DrawOrder"]
        );
        assert_eq!(
            columns[0].children[0]
                .children
                .iter()
                .map(|panel| panel.panel_name.as_str())
                .collect::<Vec<_>>(),
            ["Deformers", "Assets"]
        );
        assert_eq!(columns[1].children[0].panel_name, "ModelingViewport");
        assert_eq!(
            columns[2].children[0]
                .children
                .iter()
                .map(|p| p.panel_name.as_str())
                .collect::<Vec<_>>(),
            ["Properties", "Relations"]
        );
        assert_eq!(columns[2].children[1].children[0].panel_name, "Parameters");
        let keyforms = gpui_kit::component::dock::PanelId::from(
            dock.document_panels[&zipzi_editor_core::PanelKind::Keyforms].entity_id(),
        );
        assert!(dock.area.read(cx).panel(keyforms).is_none());
        assert_eq!(
            dock.document_panels.len(),
            zipzi_editor_core::PanelKind::DOCUMENT_PANELS.len()
        );
    });
}

#[gpui_kit::test]
fn reset_layout_saves_measured_center_size(cx: &mut TestAppContext) {
    use crate::docking::LayoutConfig;
    use gpui_kit::component::dock::PanelInfo;
    use zipzi_editor_core::ConfigStore;

    let harness = setup(cx);
    harness.in_window(cx, |window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.reset_layout(window, cx));
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
        assert!(window.simulate_next_frame(cx) > 0);
    });
    let saved = ConfigStore::new(harness._config_dir.path())
        .read::<LayoutConfig>("layout-function-modeling.json")
        .unwrap()
        .unwrap()
        .layout;
    let PanelInfo::Stack { sizes, .. } = &saved.center.info else {
        panic!("default center should be a split");
    };
    assert_eq!(saved.center.info.axis(), Some(gpui_kit::Axis::Horizontal));
    assert_eq!(sizes.len(), 3);
    assert!(sizes.iter().all(|size| size.as_f32() > 0.));
    assert!(sizes[1].as_f32() > sizes[0].as_f32());
    assert!(sizes[1].as_f32() > sizes[2].as_f32());
}

#[gpui_kit::test]
fn mesh_thumbnails_share_images_and_reuse_them_after_selection_and_edits(cx: &mut TestAppContext) {
    let harness = setup(cx);
    cx.run_until_parked();
    let (cache, id, original) = harness.view.read_with(cx, |view, cx| {
        let id = view.editor.selected_layer().unwrap().id;
        let cache = view.mesh_thumbnails.clone();
        let image = cache
            .read(cx)
            .cached_image(&id)
            .expect("visible row thumbnail completed");
        (cache, id, image)
    });
    harness.in_window(cx, |window, cx| {
        // Same image is shared by both trees and repeated visible-range requests.
        cache.update(cx, |cache, cx| {
            let images = cache.request(&harness.view, &[&id], window, cx);
            assert!(std::sync::Arc::ptr_eq(
                images[0].as_ref().unwrap(),
                &original
            ));
            assert!(!cache.cache_state().1);
        });
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(zipzi_editor_core::EditorCommand::SetObjectVisible {
                    object: zipzi_editor_core::ObjectRef::new(
                        zipzi_editor_core::ObjectKind::Mesh,
                        id.clone(),
                    ),
                    visible: false,
                })
                .unwrap();
            view.editor
                .execute(zipzi_editor_core::EditorCommand::Select(id.clone()))
                .unwrap();
            cx.notify();
        });
        window.render_frame(cx);
        cache.update(cx, |cache, cx| {
            let images = cache.request(&harness.view, &[&id], window, cx);
            assert!(std::sync::Arc::ptr_eq(
                images[0].as_ref().unwrap(),
                &original
            ));
            assert!(
                !cache.cache_state().1,
                "appearance edits must not rasterize again"
            );
        });
    });
}

#[gpui_kit::test]
fn mesh_thumbnail_cache_is_bounded_and_releases_evicted_atlas_entries(cx: &mut TestAppContext) {
    let harness = setup(cx);
    cx.run_until_parked();
    let (cache, id) = harness.view.read_with(cx, |view, _| {
        (
            view.mesh_thumbnails.clone(),
            view.editor.selected_layer().unwrap().id,
        )
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        let image = cache.read(cx).cached_image(&id).unwrap();
        assert!(window.has_image_atlas_entry(&image));
        for i in 0..600 {
            cache.update(cx, |cache, cx| {
                cache.request(&harness.view, &[&format!("untextured-{i}")], window, cx);
            });
        }
        assert_eq!(cache.read(cx).cache_state(), (512, false));
        assert!(cache.read(cx).cached_image(&id).is_none());
        // GPUI pins tiles painted by the current frame. Redraw the tree with
        // the evicted thumbnail missing, while holding the image Arc alive.
        assert!(window.has_image_atlas_entry(&image));
        window.refresh();
        window.render_frame(cx);
        assert!(
            !window.has_image_atlas_entry(&image),
            "eviction must free the GPU atlas entry on the first inactive frame"
        );
    });
}

#[gpui_kit::test]
fn switching_documents_cancels_pending_mesh_thumbnails(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let cache = harness
        .view
        .read_with(cx, |view, _| view.mesh_thumbnails.clone());
    harness.in_window(cx, |window, cx| {
        assert!(
            cache.read(cx).cache_state().1,
            "first batch is still pending"
        );
        harness.view.update(cx, |view, cx| {
            view.editor.new_document().unwrap();
            // Clear even when neither tree renders (e.g. both panels are hidden).
            view.refresh_document(window, cx);
        });
        assert_eq!(cache.read(cx).cache_state(), (0, false));
    });
    cx.run_until_parked();
    cache.read_with(cx, |cache, _| assert_eq!(cache.cache_state(), (0, false)));
}

#[gpui_kit::test]
fn mesh_thumbnails_only_generate_for_virtualized_rows(cx: &mut TestAppContext) {
    let (document, assets) = super::document_fixture::sample_document().unwrap();
    let mut session = crate::test_fixture::open_fixture(document.path().unwrap()).unwrap();
    let template = session
        .snapshot()
        .document()
        .mesh(document.selected_id().unwrap())
        .unwrap()
        .clone();
    crate::test_fixture::publish_fixture(&mut session, "Many meshes", |edit| {
        for i in 0..200 {
            let mut mesh = template.clone();
            mesh.id = uuid::Uuid::new_v4().to_string();
            mesh.runtime_id = mesh.id.clone();
            mesh.name = format!("Mesh {i}");
            crate::test_fixture::insert_fixture_mesh(edit, mesh)?;
        }
        Ok(())
    })
    .unwrap();
    let saved = crate::test_fixture::save_fixture(&mut session, document.path().unwrap()).unwrap();
    let harness = super::setup_with_document(
        cx,
        zipzi_editor_core::Document::open(&saved.path).unwrap(),
        assets,
    );
    cx.run_until_parked();
    harness.view.read_with(cx, |view, cx| {
        let (entries, _) = view.mesh_thumbnails.read(cx).cache_state();
        assert!(
            entries > 0 && entries < 60,
            "only visible rows should enter the cache, got {entries} out of 201 meshes"
        );
    });
}

#[gpui_kit::test]
fn tree_lock_button_preserves_selection_and_other_tree_can_unlock(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};
    let harness = setup(cx);
    let (target, original) = harness.view.read_with(cx, |view, _| {
        (
            ObjectRef::new(
                ObjectKind::Mesh,
                view.editor
                    .layers()
                    .iter()
                    .find(|l| l.name == "Second")
                    .unwrap()
                    .id
                    .clone(),
            ),
            view.editor.document().unwrap().context().selections.clone(),
        )
    });
    harness.in_window(cx, |window, cx| {
        window.hover(format!("parts-item-Mesh:{}", target.id), cx);
        window.click(format!("parts-lock-{}", target.id), cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert!(doc.object_state_index().state(&target).explicit.locked);
        assert_eq!(doc.context().selections, original);
        assert_eq!(doc.history_lengths(), (1, 0));
    });
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let panel = gpui_kit::component::dock::PanelId::from(dock.deformer_tree.entity_id());
            dock.area
                .update(cx, |area, cx| area.select_panel(panel, window, cx));
        });
        window.render_frame(cx);
        window.click(format!("deformer-lock-{}", target.id), cx);
    });
    harness.view.update(cx, |view, cx| {
        assert!(
            !view
                .editor
                .document()
                .unwrap()
                .object_state_index()
                .is_locked(&target)
        );
        view.editor.execute(EditorCommand::Undo).unwrap();
        assert!(
            view.editor
                .document()
                .unwrap()
                .object_state_index()
                .is_locked(&target)
        );
        cx.notify();
    });
}

#[gpui_kit::test]
fn inherited_lock_button_opens_options_without_selecting_or_unlocking_parent(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (mut doc, assets) = super::document_fixture::sample_document_with_parts().unwrap();
    let parent = ObjectRef::new(ObjectKind::Part, uuid::Uuid::from_u128(101).to_string());
    let mesh = doc.layers()[0].id.clone();
    doc.set_objects_locked(&[parent.clone()], true).unwrap();
    let harness = super::setup_with_document(cx, doc, assets);
    let selection = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().context().selections.clone()
    });
    harness.in_window(cx, |window, cx| {
        window.click(format!("parts-lock-{mesh}"), cx);
        assert!(
            window
                .find(format!("locate-state-source-{}", parent.id))
                .visible()
        );
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.context().selections, selection);
        assert!(doc.object_state_index().state(&parent).explicit.locked);
        assert!(
            !doc.object_state_index()
                .state(&ObjectRef::new(ObjectKind::Mesh, mesh))
                .explicit
                .locked
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
}

#[gpui_kit::test]
fn inherited_eye_explains_source_and_only_changes_it_on_explicit_choice(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (mut doc, assets) = super::document_fixture::sample_document_with_parts().unwrap();
    let part = ObjectRef::new(ObjectKind::Part, uuid::Uuid::from_u128(101).to_string());
    let mesh = ObjectRef::new(ObjectKind::Mesh, doc.layers()[0].id.clone());
    doc.set_object_visible(&part, false).unwrap();
    doc.select(&doc.layers()[1].id.clone()).unwrap();
    let selection = doc.context().selections.clone();
    let harness = super::setup_with_document(cx, doc, assets);
    harness.in_window(cx, |window, cx| {
        window.click(format!("parts-vis-{}", mesh.id), cx);
        assert!(
            window
                .find(format!("locate-state-source-{}", part.id))
                .visible()
        );
        harness.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.context().selections, selection);
            assert_eq!(doc.history_lengths(), (1, 0));
            assert!(!doc.object_state(&mesh).visible());
            assert!(!doc.object_state(&mesh).explicit.hidden_in_editor);
        });
        window.click(format!("change-state-source-{}", part.id), cx);
        harness.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.context().selections, selection);
            assert!(doc.object_state(&mesh).visible());
            assert_eq!(doc.history_lengths(), (2, 0));
        });
    });
}

#[gpui_kit::test]
fn model_enabled_property_is_read_only_and_independent_of_the_editor_eye(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    for enabled in [true, false] {
        let (mut doc, assets) = super::document_fixture::sample_document_with_parts().unwrap();
        let mesh = ObjectRef::new(ObjectKind::Mesh, doc.layers()[0].id.clone());
        doc.select(&mesh.id).unwrap();
        if !enabled {
            doc.set_object_property(&mesh, "enabled", enabled.into())
                .unwrap();
        }
        let history = doc.history_lengths();
        let harness = super::setup_with_document(cx, doc, assets);
        super::properties::show(&harness, "object-property-enabled", cx);
        harness.in_window(cx, |window, cx| {
            assert!(window.try_find("object-model-enabled").is_none());
            assert_eq!(window.find("object-property-enabled").checked(), None);
            harness.view.read_with(cx, |view, _| {
                let doc = view.editor.document().unwrap();
                assert_eq!(
                    doc.object_index().get(&mesh).unwrap().enabled,
                    Some(enabled)
                );
                assert_eq!(doc.history_lengths(), history);
            });

            for (edit, visible) in [(1, false), (2, true)] {
                window.click(format!("parts-vis-{}", mesh.id), cx);
                assert!(window.try_find("object-model-enabled").is_none());
                assert_eq!(window.find("object-property-enabled").checked(), None);
                harness.view.read_with(cx, |view, _| {
                    let doc = view.editor.document().unwrap();
                    assert_eq!(
                        doc.object_index().get(&mesh).unwrap().enabled,
                        Some(enabled)
                    );
                    assert_eq!(doc.object_state(&mesh).visible(), visible);
                    assert_eq!(doc.context().inspected.as_ref(), Some(&mesh));
                    assert_eq!(doc.history_lengths(), (history.0 + edit, 0));
                });
            }
        });
    }
}
