use super::{document_fixture, setup_with_document};
use gpui_kit::{TestAppContext, px, size, test::TestWindowExt};
use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef, ParameterDraft};

fn id(index: u128) -> String {
    uuid::Uuid::from_u128(index).to_string()
}

#[gpui_kit::test]
fn related_filter_tracks_selection_and_preserves_matching_group_ancestors(cx: &mut TestAppContext) {
    use zipzi_editor_core::{OrdinaryBindingAction as A, ParameterGroupDraft};

    let (mut document, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let meshes: Vec<_> = document
        .layers()
        .iter()
        .map(|mesh| mesh.id.clone())
        .collect();
    let mut groups: Vec<String> = Vec::new();
    for (name, parent_id) in [("Parent", None), ("Nested", Some(0)), ("Unrelated", None)] {
        let group = document
            .create_parameter_group(
                ParameterGroupDraft {
                    name: name.into(),
                    runtime_id: name.into(),
                    parent_id: parent_id.map(|i| groups[i].clone()),
                },
                document.parameter_model_revision(),
            )
            .unwrap();
        groups.push(group);
    }
    let mut parameters = Vec::new();
    for (name, group_id) in [
        ("Direct", Some(groups[1].clone())),
        ("Inherited", None),
        ("Unrelated", Some(groups[2].clone())),
    ] {
        parameters.push(
            document
                .create_parameter(ParameterDraft {
                    name: name.into(),
                    runtime_id: name.into(),
                    group_id,
                    ..Default::default()
                })
                .unwrap(),
        );
    }
    for (target, parameter) in [
        (ObjectRef::new(ObjectKind::Mesh, &meshes[0]), &parameters[0]),
        (
            ObjectRef::new(ObjectKind::Deformer, id(501)),
            &parameters[1],
        ),
    ] {
        let plan = document.plan_ordinary_binding(&A::Create(target)).unwrap();
        document.execute_ordinary_binding(&plan).unwrap();
        let plan = document
            .plan_ordinary_binding(&A::AddAxis {
                binding: plan.binding,
                parameter: parameter.clone(),
            })
            .unwrap();
        document.execute_ordinary_binding(&plan).unwrap();
    }
    document
        .select_objects(vec![ObjectRef::new(ObjectKind::Mesh, &meshes[0])])
        .unwrap();
    let before = document.parameters();
    let history = document.history_lengths();
    let harness = setup_with_document(cx, document, assets);
    cx.simulate_window_resize(harness.window, size(px(1100.), px(1400.)));
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        for parameter in &parameters {
            assert!(window.find(format!("parameter-name-{parameter}")).visible());
        }
        window.click(format!("parameter-group-toggle-{}", groups[1]), cx);
        window.click("parameters-filter-related", cx);
        // A collapsed matching group and its ancestors survive the filter.
        for group in &groups[..2] {
            assert!(window.find(format!("parameter-group-{group}")).visible());
        }
        assert!(
            window
                .try_find(format!("parameter-group-{}", groups[2]))
                .is_none()
        );
        assert!(
            window
                .try_find(format!("parameter-name-{}", parameters[0]))
                .is_none()
        );
        assert!(
            window
                .find(format!("parameter-name-{}", parameters[1]))
                .visible()
        );
        assert!(
            window
                .try_find(format!("parameter-name-{}", parameters[2]))
                .is_none()
        );
        window.click(format!("parameter-group-toggle-{}", groups[1]), cx);
        assert!(
            window
                .find(format!("parameter-name-{}", parameters[0]))
                .visible()
        );
        // Inspecting a parameter retains the scene selection used by the filter.
        window.click(format!("parameter-name-{}", parameters[0]), cx);
        assert!(
            window
                .find(format!("parameter-name-{}", parameters[1]))
                .visible()
        );
    });

    for (selection, expected) in [
        (vec![ObjectRef::new(ObjectKind::Mesh, &meshes[1])], vec![1]),
        (
            meshes
                .iter()
                .map(|mesh| ObjectRef::new(ObjectKind::Mesh, mesh))
                .collect(),
            vec![0, 1],
        ),
        (Vec::new(), (0..parameters.len()).collect()),
    ] {
        harness.view.update(cx, |view, cx| {
            let result = view.editor.execute(EditorCommand::SelectObjects(selection));
            view.complete_edit(result, cx);
        });
        cx.run_until_parked();
        harness.in_window(cx, |window, cx| {
            window.render_frame(cx);
            for (index, parameter) in parameters.iter().enumerate() {
                assert_eq!(
                    window
                        .try_find(format!("parameter-name-{parameter}"))
                        .is_some(),
                    expected.contains(&index),
                    "parameter {index}, expected visible indices {expected:?}"
                );
            }
            assert_eq!(
                window
                    .try_find(format!("parameter-group-{}", groups[0]))
                    .is_some(),
                expected.contains(&0)
            );
        });
    }
    harness.in_window(cx, |window, cx| {
        window.click("parameters-filter-related", cx);
        for parameter in &parameters {
            assert!(window.find(format!("parameter-name-{parameter}")).visible());
        }
        assert!(
            window
                .find(format!("parameter-group-{}", groups[2]))
                .visible()
        );
    });
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert_eq!(document.parameters(), before);
        assert_eq!(document.history_lengths(), history);
    });
}

#[gpui_kit::test]
fn titlebar_toggle_folds_all_groups_and_keeps_root_parameters_visible(cx: &mut TestAppContext) {
    let (mut document, assets) = document_fixture::sample_document_with_parameter_groups().unwrap();
    document.set_preview_parameter(&id(3), 0.7).unwrap();
    let before = document.parameters();
    let history = document.history_lengths();
    let selection = document.context().selections.clone();
    let harness = setup_with_document(cx, document, assets);
    cx.simulate_window_resize(harness.window, size(px(1100.), px(1400.)));
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(
            (window
                .find("parameters-toggle-expansion")
                .bounds()
                .size
                .height
                - px(20.))
            .abs()
                <= px(0.5)
        );
        // A partly collapsed hierarchy expands fully on the next click.
        window.click(format!("parameter-group-toggle-{}", id(102)), cx);
        window.click("parameters-toggle-expansion", cx);
        for parameter in 1..=5 {
            assert!(
                window
                    .find(format!("parameter-name-{}", id(parameter)))
                    .visible()
            );
        }
        window.click("parameters-toggle-expansion", cx);
        for parameter in 1..=4 {
            assert!(
                window
                    .try_find(format!("parameter-name-{}", id(parameter)))
                    .is_none()
            );
        }
        assert!(window.find(format!("parameter-name-{}", id(5))).visible());
        assert_eq!(
            window
                .find(format!("parameter-group-{}", id(101)))
                .expanded(),
            Some(false)
        );
        window.click("parameters-toggle-expansion", cx);
        for parameter in 1..=5 {
            assert!(
                window
                    .find(format!("parameter-name-{}", id(parameter)))
                    .visible()
            );
        }
        assert_eq!(
            window
                .find(format!("parameter-group-{}", id(102)))
                .expanded(),
            Some(true)
        );
    });
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert_eq!(document.parameters(), before);
        assert_eq!(document.history_lengths(), history);
        assert_eq!(document.context().selections, selection);
    });
    let (document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let flat = setup_with_document(cx, document, assets);
    flat.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click("parameters-toggle-expansion", cx);
        assert!(window.find(format!("parameter-name-{}", id(1))).visible());
    });
}

#[gpui_kit::test]
fn grouped_parameters_preserve_hierarchy_values_and_independent_collapse(cx: &mut TestAppContext) {
    let (mut document, assets) = document_fixture::sample_document_with_parameter_groups().unwrap();
    document.set_preview_parameter(&id(3), 0.7).unwrap();
    let before = document.parameters();
    let history = document.history_lengths();
    let harness = setup_with_document(cx, document, assets);
    cx.simulate_window_resize(harness.window, size(px(1100.), px(1400.)));
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("parameter-groups-toggle").is_none());
        for group in [101, 102, 104] {
            assert!(
                window
                    .try_find(format!("parameter-group-count-{}", id(group)))
                    .is_none()
            );
        }
        assert!(window.try_find("parameter-group-ungrouped").is_none());
        let row_y = |window: &mut gpui_kit::Window, index| {
            window
                .find(format!("parameter-name-{}", id(index)))
                .bounds()
                .top()
        };
        assert!(row_y(window, 1) < row_y(window, 3));
        assert!(row_y(window, 4) < row_y(window, 2));
        assert!(row_y(window, 2) < row_y(window, 5));
        let face = window
            .find(format!("parameter-group-toggle-{}", id(101)))
            .bounds();
        let eyes = window
            .find(format!("parameter-group-toggle-{}", id(102)))
            .bounds();
        assert!(eyes.top() > face.top());

        window.click(format!("parameter-group-toggle-{}", id(102)), cx);
        assert_eq!(
            window
                .find(format!("parameter-group-{}", id(102)))
                .expanded(),
            Some(false)
        );
        assert!(
            window
                .try_find(format!("parameter-name-{}", id(3)))
                .is_none()
        );
        assert!(
            window
                .try_find(format!("parameter-name-{}", id(1)))
                .is_some()
        );
        window.click(format!("parameter-group-toggle-{}", id(101)), cx);
        assert!(
            window
                .try_find(format!("parameter-group-{}", id(102)))
                .is_none()
        );
        window.click(format!("parameter-group-toggle-{}", id(101)), cx);
        assert_eq!(
            window
                .find(format!("parameter-group-{}", id(102)))
                .expanded(),
            Some(false)
        );

        window.click(format!("parameter-group-toggle-{}", id(102)), cx);
        assert!(
            window
                .try_find("parameter-group-toggle-ungrouped")
                .is_none()
        );
        assert!(
            window
                .try_find(format!("parameter-name-{}", id(5)))
                .is_some()
        );
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.parameters(), before);
        assert_eq!(doc.history_lengths(), history);
        assert!(!doc.modified());
    });
}

#[gpui_kit::test]
fn creating_inside_a_collapsed_nested_group_reveals_the_parameter(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_parameter_groups().unwrap();
    let harness = setup_with_document(cx, document, assets);
    cx.simulate_window_resize(harness.window, size(px(1100.), px(1400.)));
    let created = harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click(format!("parameter-group-toggle-{}", id(102)), cx);
        window.click(format!("parameter-group-toggle-{}", id(101)), cx);
        harness.view.update(cx, |view, cx| {
            let result = view
                .editor
                .execute(EditorCommand::CreateParameter(ParameterDraft {
                    name: "New eye".into(),
                    group_id: Some(id(102)),
                    ..Default::default()
                }));
            view.complete_edit(result, cx);
        });
        let panel = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .parameters
            .clone();
        let created = harness
            .editor(cx)
            .active_inspection()
            .unwrap()
            .object()
            .unwrap();
        let document = harness.editor(cx).active_id().unwrap();
        panel.update(cx, |panel, cx| {
            panel.locate_moved_object(document, &created, window, cx)
        });
        window.render_frame(cx);
        let created = harness.document(cx).parameters().last().unwrap().id.clone();
        assert!(window.find(format!("parameter-name-{created}")).visible());
        assert_eq!(
            window
                .find(format!("parameter-group-{}", id(101)))
                .expanded(),
            Some(true)
        );
        assert_eq!(
            window
                .find(format!("parameter-group-{}", id(102)))
                .expanded(),
            Some(true)
        );
        harness.view.update(cx, |view, cx| {
            let result = view.editor.execute(EditorCommand::Undo);
            view.complete_edit(result, cx);
        });
        created
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find(format!("parameter-name-{created}"))
                .is_none()
        );
        harness.view.update(cx, |view, cx| {
            let result = view.editor.execute(EditorCommand::Redo);
            view.complete_edit(result, cx);
        });
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find(format!("parameter-name-{created}")).visible());
    });
}

#[gpui_kit::test]
fn group_inspection_keeps_the_group_expanded_and_modal_blocks_group_controls(
    cx: &mut TestAppContext,
) {
    let (document, assets) = document_fixture::sample_document_with_parameter_groups().unwrap();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-group-name-{}", id(101)), cx);
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor.document().unwrap().context().inspected,
                Some(ObjectRef::new(ObjectKind::ParameterGroup, id(101)))
            );
        });
        assert_eq!(
            window
                .find(format!("parameter-group-{}", id(101)))
                .expanded(),
            Some(true)
        );
        harness.view.update(cx, |view, cx| {
            view.modal = true;
            cx.notify();
        });
        window.render_frame(cx);
        window.click(format!("parameter-group-toggle-{}", id(101)), cx);
        assert_eq!(
            window
                .find(format!("parameter-group-{}", id(101)))
                .expanded(),
            Some(true)
        );
        assert!(window.try_find("parameter-groups-toggle").is_none());
    });
}

#[gpui_kit::test]
fn focus_button_and_function_tabs_reveal_the_selected_parameter(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_parameter_groups().unwrap();
    let h = setup_with_document(cx, document, assets);
    cx.simulate_window_resize(h.window, size(px(1440.), px(1400.)));
    let name = |n| format!("parameter-name-{}", id(n));
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click(name(3), cx);
        w.render_frame(cx);
        w.click("parameters-toggle-expansion", cx);
        w.render_frame(cx);
        assert!(w.try_find(name(3)).is_none());
        w.click("parameters-current", cx);
        w.render_frame(cx);
        assert!(w.find(name(3)).visible());
        w.double_click(name(3), cx);
        w.render_frame(cx);
        w.click(name(5), cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).active_parameter_axis(), Some(id(5).as_str()));
        w.click("parameters-filter-related", cx);
        w.render_frame(cx);
        w.click(format!("parameter-group-toggle-{}", id(101)), cx);
        w.render_frame(cx);
        assert!(w.try_find(name(3)).is_none());
        w.click(format!("function-tab-parameter/{}", id(3)), cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert_eq!(h.editor(cx).active_parameter_axis(), Some(id(3).as_str()));
        assert!(w.find(name(3)).visible());
        assert_eq!(
            w.find(format!("parameter-row-{}", id(3))).selected(),
            Some(true)
        );
        assert_eq!(w.find("parameters-filter-related").checked(), Some(true));
    });
}

#[gpui_kit::test]
fn focus_parameter_reveals_an_unrelated_row(cx: &mut TestAppContext) {
    let (mut document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let unrelated = document
        .create_parameter(ParameterDraft {
            runtime_id: "Other".into(),
            name: "Other".into(),
            ..Default::default()
        })
        .unwrap();
    let h = setup_with_document(cx, document, assets);
    let row = format!("parameter-name-{unrelated}");
    h.in_window(cx, |w, cx| {
        w.click(row.clone(), cx);
        w.render_frame(cx);
        w.click("parameters-filter-related", cx);
        w.render_frame(cx);
        assert!(w.try_find(row.clone()).is_none());
        w.click("parameters-current", cx);
        w.render_frame(cx);
        assert!(w.find(row).visible());
        assert_eq!(w.find("parameters-filter-related").checked(), Some(false));
    });
}
