use super::{document_fixture, setup, setup_with_document};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;
use zipzi_editor_core::property as schema;
mod deformer_basic;
mod deformer_original;
mod part_offscreen;
mod warp_authoring;

pub(super) fn bone_document() -> (
    zipzi_editor_core::Document,
    tempfile::TempDir,
    zipzi_editor_core::ObjectRef,
) {
    let (mut d, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let plan = d
        .plan_scene_object_creation(
            zipzi_editor_core::SceneObjectType::Bone,
            "Segment".into(),
            &[],
        )
        .unwrap();
    let bone = d
        .execute_scene_object_creation(&plan)
        .unwrap()
        .suggested_selection[0]
        .clone();
    d.set_object_property(&bone, schema::bone::LENGTH.path, serde_json::json!(32.))
        .unwrap();
    let path = d.save(&assets.path().join("bone-scale")).unwrap().path;
    (
        zipzi_editor_core::Document::open(&path).unwrap(),
        assets,
        bone,
    )
}

#[gpui_kit::test]
fn releasing_an_idle_properties_panel_unregisters_its_timeline(cx: &mut TestAppContext) {
    let h = setup(cx);
    let timeline = h.in_window(cx, |window, cx| {
        let panel = crate::panels::properties::PropertiesPanel::new(h.view.downgrade(), window, cx);
        let timeline = panel.read(cx).timeline_id;
        h.view.update(cx, |view, _| {
            view.editor.set_timeline_visible(timeline, true);
            assert!(view.editor.timeline_binding(timeline).is_some());
        });
        drop(panel);
        timeline
    });
    cx.run_until_parked();
    assert!(h.view.read_with(cx, |view, _| {
        view.editor.timeline_binding(timeline).is_none()
    }));
}

fn warp_grid_document() -> (
    zipzi_editor_core::Document,
    tempfile::TempDir,
    zipzi_editor_core::ObjectRef,
) {
    let (mut document, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let object = document_fixture::object(zipzi_editor_core::ObjectKind::Deformer, 502);
    document.navigate(object.clone()).unwrap();
    (document, assets, object)
}

pub(super) fn choose_reference(
    h: &super::Harness,
    field: &str,
    query: &str,
    cx: &mut TestAppContext,
) {
    show(h, field, cx);
    h.in_window(cx, |window, cx| {
        window.click(field.to_owned(), cx);
        window.render_frame(cx);
        window.input(query, cx);
    });
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(150));
    cx.run_until_parked();
    h.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn deformer_properties_part_and_parent_choices_use_native_plans(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, PropertyValue};
    let (document, assets, object) = warp_grid_document();
    let h = setup_with_document(cx, document, assets);
    choose_reference(&h, "property-select-part_id", "Face", cx);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&object).unwrap()[&schema::deformer::PART.key],
            PropertyValue::Text(document_fixture::object(ObjectKind::Part, 101).id)
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
    choose_reference(&h, "property-select-parent_id", "Model space", cx);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&object).unwrap()[&schema::deformer::PARENT.key],
            PropertyValue::Text(String::new())
        );
        assert_eq!(doc.history_lengths(), (2, 0));
        assert!(view.feedback.error.is_none());
    });
    h.view.update(cx, |view, cx| {
        let result = view.editor.execute(zipzi_editor_core::EditorCommand::Undo);
        view.complete_edit(result, cx);
    });
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&object).unwrap()[&schema::deformer::PARENT.key],
            PropertyValue::Text(document_fixture::object(ObjectKind::Deformer, 501).id)
        );
        assert_eq!(doc.history_lengths(), (1, 1));
    });
}

#[gpui_kit::test]
fn deformer_properties_mixed_selection_requires_a_single_target(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditorCommand, ObjectKind};
    let (document, assets, warp) = warp_grid_document();
    let h = setup_with_document(cx, document, assets);
    h.view.update(cx, |view, cx| {
        view.editor
            .execute(EditorCommand::SelectObjects(vec![
                document_fixture::object(ObjectKind::Deformer, 501),
                warp,
            ]))
            .unwrap();
        view.redraw(cx);
    });
    h.view.read_with(cx, |view, _| {
        let target = crate::properties::target(&view.editor).unwrap();
        assert!(target.definition(&view.editor).fields.is_empty());
        assert!(!target.editable(&view.editor));
    });
}

fn part_properties_document() -> (zipzi_editor_core::Document, tempfile::TempDir) {
    let (mut document, assets) = document_fixture::sample_document_with_parts().unwrap();
    document
        .navigate(document_fixture::object(
            zipzi_editor_core::ObjectKind::Part,
            101,
        ))
        .unwrap();
    (document, assets)
}

#[gpui_kit::test]
fn setup_edits_bound_objects_without_overwriting_their_samples(cx: &mut TestAppContext) {
    use zipzi_editor_core::{
        EditorCommand, ObjectKind, ObjectRef, PropertyScope, PropertyValue, SamplingAction,
        SceneObjectType as Scene,
    };
    for (kind, setup, pose, text, expected) in [
        (
            Scene::Mesh,
            schema::mesh::NAME,
            schema::mesh::OPACITY,
            "Face",
            PropertyValue::Text("Face".into()),
        ),
        (
            Scene::Bone,
            schema::bone::LENGTH,
            schema::bone::X,
            "21",
            PropertyValue::Float(21.),
        ),
        (
            Scene::Warp,
            schema::deformer::NAME,
            schema::deformer::OPACITY,
            "Warped",
            PropertyValue::Text("Warped".into()),
        ),
    ] {
        let (mut doc, assets) = document_fixture::sample_document_with_binding(true).unwrap();
        let object = if kind == Scene::Mesh {
            ObjectRef::new(ObjectKind::Mesh, &doc.layers()[0].id)
        } else {
            let plan = doc
                .plan_scene_object_creation(kind, "Target".into(), &[])
                .unwrap();
            doc.execute_scene_object_creation(&plan)
                .unwrap()
                .suggested_selection[0]
                .clone()
        };
        doc.navigate(object.clone()).unwrap();
        let h = super::setup_character_document(cx, doc, assets);
        let check_fields = |editor: &zipzi_editor_core::Editor, in_setup: bool| {
            let target = crate::properties::target(editor).unwrap();
            assert_eq!(target.object, object);
            assert!(matches!(
                target.scope,
                PropertyScope::MeshCell { .. } | PropertyScope::Shape { .. }
            ));
            assert!(target.editable(editor));
            let form = target.definition(editor);
            assert_eq!(
                form.field(setup.key).unwrap().binding.readonly,
                !in_setup,
                "{kind:?}"
            );
            assert_eq!(
                form.field(pose.key).unwrap().binding.readonly,
                in_setup,
                "{kind:?}"
            );
        };
        let (before, history, original) = h.view.update(cx, |view, cx| {
            let editor = &mut view.editor;
            let id = editor.active_id().unwrap();
            if kind != Scene::Mesh {
                editor
                    .execute(EditorCommand::SelectObjects(vec![object.clone()]))
                    .unwrap();
                let doc = editor.document().unwrap();
                let plan = doc
                    .plan_parameter_sampling(
                        doc.parameter_timeline().unwrap().source(),
                        std::slice::from_ref(&object),
                        SamplingAction::Three,
                    )
                    .unwrap();
                editor.execute_parameter_sampling(id, &plan).unwrap();
                editor.inspect_authoring_object(id, object.clone()).unwrap();
            }
            check_fields(editor, false);
            editor.enter_setup(id).unwrap();
            editor.inspect_authoring_object(id, object.clone()).unwrap();
            check_fields(editor, true);
            let doc = editor.document().unwrap();
            let baseline = (
                doc.skeletal_document(),
                doc.history_lengths().0,
                doc.property_values(&object).unwrap()[&setup.key].clone(),
            );
            view.redraw(cx);
            baseline
        });
        fill(
            &h,
            &format!("property-input-{}", setup.key.name()),
            text,
            cx,
        );
        h.in_window(cx, |window, cx| window.press("enter", cx));
        cx.run_until_parked();
        h.view.update(cx, |view, _| {
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (history + 1, 0));
            assert_eq!(doc.property_values(&object).unwrap()[&setup.key], expected);
            let after = doc.skeletal_document();
            assert_eq!(
                before.binding_for_mesh(&object.id),
                after.binding_for_mesh(&object.id)
            );
            assert!(
                before
                    .bindings_for_scene(&object.id)
                    .eq(after.bindings_for_scene(&object.id))
            );
            view.editor.execute(EditorCommand::Undo).unwrap();
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (history, 1));
            assert_eq!(doc.property_values(&object).unwrap()[&setup.key], original);
        });
    }
}

#[gpui_kit::test]
fn bone_properties_inputs_keep_precision_and_switch_concrete_forms(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditorCommand, ObjectKind, PropertyValue};
    let (mut document, assets, bone) = bone_document();
    let warp = document_fixture::object(ObjectKind::Deformer, 502);
    document.navigate(bone.clone()).unwrap();
    let harness = setup_with_document(cx, document, assets);
    super::scene_creation_commands::expand_bone_section(&harness, "skeletal.bone_transform", cx);
    for (field, value) in [
        ("x", "10000000.12345679"),
        ("y", "-23.987654321"),
        ("rotation", "1080"),
        ("scale_x", "0.25"),
        ("base_angle", "-30"),
        ("model_opacity", "125.005"),
    ] {
        fill(&harness, &format!("property-input-{field}"), value, cx);
        harness.in_window(cx, |window, cx| {
            window.press("enter", cx);
            window.render_frame(cx);
        });
    }
    show(&harness, "property-toggle-reflect_x", cx);
    harness.in_window(cx, |window, cx| {
        window.click("property-toggle-reflect_x", cx);
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        use schema::bone as fields;
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        let doc = view.editor.document().unwrap();
        let values = doc.property_values(&bone).unwrap();
        assert_eq!(
            values[&fields::X.key],
            PropertyValue::Double(10_000_000.123_456_79)
        );
        assert_eq!(
            values[&fields::Y.key],
            PropertyValue::Double(-23.987_654_321)
        );
        assert_eq!(values[&fields::ROTATION.key], PropertyValue::Float(1080.));
        assert_eq!(values[&fields::SCALE_X.key], PropertyValue::Float(0.25));
        assert_eq!(values[&fields::BASE_ANGLE.key], PropertyValue::Float(-30.));
        assert_eq!(
            values[&fields::MODEL_OPACITY.key],
            PropertyValue::Float(1.25005)
        );
        assert_eq!(values[&fields::REFLECT_X.key], PropertyValue::Bool(true));
        assert_eq!(doc.history_lengths(), (7, 0));
    });
    for object in [&warp, &bone] {
        harness.in_window(cx, |window, cx| {
            harness.view.update(cx, |view, cx| {
                view.editor
                    .execute(EditorCommand::Navigate(object.clone()))
                    .unwrap();
                view.redraw(cx);
            });
            window.render_frame(cx);
        });
        harness.view.read_with(cx, |view, _| {
            let target = crate::properties::target(&view.editor).unwrap();
            assert_eq!(&target.object, object);
            let definition = target.definition(&view.editor);
            assert_eq!(
                definition.field(schema::bone::X.key).is_some(),
                object == &bone
            );
            assert!(
                definition
                    .field(if object == &bone {
                        schema::bone::MULTIPLY.key
                    } else {
                        schema::deformer::MULTIPLY.key
                    })
                    .is_some()
            );
        });
    }
}

#[gpui_kit::test]
fn bone_properties_rotation_scrub_commits_once_and_escape_restores(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    use zipzi_editor_core::PropertyValue;
    let (mut document, assets, object) = bone_document();
    document.navigate(object.clone()).unwrap();
    let harness = setup_with_document(cx, document, assets);
    super::scene_creation_commands::expand_bone_section(&harness, "skeletal.bone_transform", cx);
    show(&harness, "property-input-rotation", cx);
    let origin = harness.in_window(cx, |window, cx| {
        let origin = window
            .within("property-input-rotation")
            .find("slide-number-input")
            .bounds()
            .center();
        press(window, origin, cx);
        origin
    });
    harness.in_window(cx, |window, cx| {
        slide(window, origin + point(px(80.), px(0.)), false, cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&object).unwrap()[&schema::bone::ROTATION.key],
            PropertyValue::Float(0.)
        );
        assert_eq!(doc.history_lengths(), (0, 0));
        let candidate = doc.object_details_json(&object).unwrap()["setup"]["rotation"]
            .as_f64()
            .unwrap();
        assert!(candidate > 0.);
    });
    harness.in_window(cx, |window, cx| {
        release(window, origin + point(px(80.), px(0.)), cx);
        window.render_frame(cx);
        press(window, origin, cx);
    });
    let committed = harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.history_lengths(), (1, 0));
        doc.property_values(&object).unwrap()[&schema::bone::ROTATION.key].clone()
    });
    harness.in_window(cx, |window, cx| {
        slide(window, origin + point(px(80.), px(0.)), false, cx);
        window.press("escape", cx);
        release(window, origin + point(px(80.), px(0.)), cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&object).unwrap()[&schema::bone::ROTATION.key],
            committed
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
}

fn part_draw_order(document: &zipzi_editor_core::Document) -> f32 {
    document
        .object_details_json(&document_fixture::object(
            zipzi_editor_core::ObjectKind::Part,
            101,
        ))
        .unwrap()["draw_order"]
        .as_f64()
        .unwrap() as f32
}

#[gpui_kit::test]
fn mesh_draw_order_and_opacity_edit_validate_and_restore_automatic_order(cx: &mut TestAppContext) {
    use zipzi_editor_core::PropertyValue;
    let harness = setup(cx);
    let object = harness.view.read_with(cx, |view, _| {
        view.editor.active_inspection().unwrap().object().unwrap()
    });
    show(&harness, "property-custom-draw_order", cx);
    harness.in_window(cx, |window, cx| {
        assert!(window.try_find("property-input-draw_order").is_none());
        window.click("property-custom-draw_order", cx);
        window.render_frame(cx);
        assert!(window.try_find("property-input-draw_order").is_some());
    });
    fill(&harness, "property-input-draw_order", "-12.5", cx);
    fill(&harness, "property-input-opacity", "35", cx);
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        let values = doc.property_values(&object).unwrap();
        assert_eq!(
            values[&schema::mesh::DRAW_ORDER.key],
            PropertyValue::OptionalFloat(Some(-12.5))
        );
        assert_eq!(
            values[&schema::mesh::OPACITY.key],
            PropertyValue::Float(0.35)
        );
        assert_eq!(doc.history_lengths(), (3, 0));
    });
    fill(&harness, "property-input-opacity", "150", cx);
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&object).unwrap()[&schema::mesh::OPACITY.key],
            PropertyValue::Float(0.35)
        );
        assert_eq!(doc.history_lengths(), (3, 0));
        assert!(view.feedback.error.is_some());
    });
    harness.in_window(cx, |window, cx| {
        let panel = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .properties
            .read(cx);
        assert_eq!(
            panel
                .field_input(schema::mesh::OPACITY.key)
                .read(cx)
                .value()
                .as_ref(),
            "35"
        );
        window.click("property-custom-draw_order", cx);
        window.render_frame(cx);
        assert!(window.try_find("property-input-draw_order").is_none());
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&object).unwrap()[&schema::mesh::DRAW_ORDER.key],
            PropertyValue::OptionalFloat(None)
        );
        assert_eq!(doc.history_lengths(), (4, 0));
    });
}

#[gpui_kit::test]
fn mesh_name_and_runtime_id_edit_without_changing_object_identity(cx: &mut TestAppContext) {
    use zipzi_editor_core::PropertyValue;
    let harness = setup(cx);
    let object = harness.view.read_with(cx, |view, _| {
        view.editor.active_inspection().unwrap().object().unwrap()
    });
    fill(&harness, "property-input-name", "Edited ArtMesh", cx);
    fill(&harness, "property-input-runtime_id", "MeshNew", cx);
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        let values = doc.property_values(&object).unwrap();
        assert_eq!(
            values[&schema::mesh::NAME.key],
            PropertyValue::Text("Edited ArtMesh".into())
        );
        assert_eq!(
            values[&schema::mesh::RUNTIME_ID.key],
            PropertyValue::Text("MeshNew".into())
        );
        assert_eq!(doc.context().inspected.as_ref(), Some(&object));
        assert_eq!(doc.history_lengths(), (2, 0));
    });
    harness.in_window(cx, |window, cx| {
        assert_eq!(
            window.find("property-title-name").label(),
            Some("Edited ArtMesh")
        );
        assert_eq!(window.find("property-title-type").label(), Some("ArtMesh"));
        assert!(window.try_find("object-property-id").is_none());
        harness.view.update(cx, |view, cx| {
            view.run_command(zipzi_editor_core::CommandId::Deselect, window, cx);
        });
        window.render_frame(cx);
        assert_eq!(window.find("property-title-name").label(), Some("Document"));
        assert_eq!(window.find("property-title-type").label(), Some("Document"));
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().context().inspected, None);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (2, 0));
    });
}

#[gpui_kit::test]
fn part_properties_edit_text_and_toggles_with_document_history(cx: &mut TestAppContext) {
    let (mut document, assets) = document_fixture::sample_document_with_parts().unwrap();
    let part = document_fixture::object(zipzi_editor_core::ObjectKind::Part, 101);
    document.navigate(part.clone()).unwrap();
    let harness = setup_with_document(cx, document, assets);
    fill(&harness, "property-input-name", "Edited Part", cx);
    harness.in_window(cx, |window, cx| {
        let panel = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .properties
            .clone();
        let input = panel.read(cx).field_input(schema::part::NAME.key);
        assert_eq!(input.read(cx).value().as_ref(), "Edited Part");
        assert!(gpui_kit::Focusable::focus_handle(input.read(cx), cx).is_focused(window));
        let forms = &harness.view.read(cx).authoring.property_forms.entries;
        assert!(
            forms.values().any(|form| form
                .fields
                .get(&schema::part::NAME.key)
                .is_some_and(|f| f.raw == "Edited Part")),
            "drafts: {forms:?}"
        );
    });
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&part).unwrap()[&schema::part::NAME.key],
            zipzi_editor_core::PropertyValue::Text("Edited Part".into())
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
    harness.in_window(cx, |window, cx| {
        window.click("property-toggle-enabled", cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&part).unwrap()[&schema::part::ENABLED.key],
            zipzi_editor_core::PropertyValue::Bool(false)
        );
        assert_eq!(doc.history_lengths(), (2, 0));
    });
    harness.update_view(cx, |view, _, cx| {
        view.editor
            .execute(zipzi_editor_core::EditorCommand::Undo)
            .unwrap();
        view.redraw(cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .property_values(&part)
                .unwrap()[&schema::part::ENABLED.key],
            zipzi_editor_core::PropertyValue::Bool(true)
        );
    });
}

pub(super) fn show(harness: &super::Harness, field: &str, cx: &mut TestAppContext) {
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        reveal(window, field, cx);
    });
}

pub(super) fn reveal(window: &mut gpui_kit::Window, field: &str, cx: &mut gpui_kit::App) {
    let mut searched_from_top = false;
    for _ in 0..60 {
        let viewport = window.find("object-properties").bounds();
        let bounds = window
            .try_find(field.to_owned())
            .map(|element| element.bounds());
        if bounds.is_some_and(|bounds| {
            bounds.top() >= viewport.top() && bounds.bottom() <= viewport.bottom()
        }) {
            break;
        }
        if bounds.is_none() && !searched_from_top {
            searched_from_top = true;
            window.scroll(
                "object-properties",
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                    gpui_kit::px(0.),
                    gpui_kit::px(100_000.),
                )),
                cx,
            );
            window.render_frame(cx);
            continue;
        }
        if bounds.is_none() {
            let group = ["bezier", "original"]
                .into_iter()
                .map(|name| format!("property-group-deformer-{name}"))
                .find(|id| {
                    window.try_find(id.clone()).is_some_and(|element| {
                        window
                            .try_find(id.replace("property-group-", "property-group-state-"))
                            .is_some_and(|state| state.expanded() == Some(false))
                            && element.bounds().top() >= viewport.top()
                            && element.bounds().bottom() <= viewport.bottom()
                    })
                });
            if let Some(group) = group {
                window.click(group, cx);
                window.render_frame(cx);
                continue;
            }
        }
        let delta = if bounds.is_some_and(|bounds| bounds.top() < viewport.top()) {
            32.
        } else {
            -32.
        };
        window.scroll(
            "object-properties",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(delta))),
            cx,
        );
        window.render_frame(cx);
    }
}

pub(super) fn select_all(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    window.press(
        if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        },
        cx,
    );
}

pub(super) fn fill(harness: &super::Harness, field: &str, text: &str, cx: &mut TestAppContext) {
    show(harness, field, cx);
    harness.in_window(cx, |window, cx| {
        window.click(field.to_owned(), cx);
        select_all(window, cx);
        window.input(text, cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn parameter_fields_submit_individually_and_invalid_blur_restores_committed_value(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (mut document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let parameter = ObjectRef::new(ObjectKind::Parameter, &document.parameters()[0].id);
    document.navigate(parameter.clone()).unwrap();
    let harness = setup_with_document(cx, document, assets);
    fill(&harness, "property-input-minimum", "10", cx);
    fill(&harness, "property-input-maximum", "20", cx);
    harness.view.read_with(cx, |view, _| {
        let form = view
            .authoring
            .property_forms
            .entries
            .values()
            .find(|form| form.fields.contains_key(&schema::parameter::MINIMUM.key))
            .unwrap();
        assert_eq!(form.fields[&schema::parameter::MINIMUM.key].raw, "0");
        assert!(!form.fields[&schema::parameter::MINIMUM.key].dirty());
        assert!(view.feedback.error.is_some());
    });
    fill(&harness, "property-input-default_value", "15", cx);
    fill(&harness, "property-input-minimum", "10", cx);
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        window.render_frame(cx);
        assert!(window.try_find("property-apply-range").is_none());
        assert!(window.try_find("property-revert-range").is_none());
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        let p = doc.parameter_draft(&parameter.id).unwrap();
        assert_eq!((p.minimum, p.maximum, p.default_value), (10., 20., 15.));
        assert_eq!(doc.history_lengths(), (3, 0));
        assert!(
            !view
                .authoring
                .property_forms
                .dirty_document(view.editor.active_id().unwrap())
        );
    });
}

#[gpui_kit::test]
fn input_failure_does_not_resize_header_or_move_the_scroll_anchor(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (mut document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    document
        .navigate(ObjectRef::new(
            ObjectKind::Parameter,
            &document.parameters()[0].id,
        ))
        .unwrap();
    let harness = setup_with_document(cx, document, assets);
    let before = harness.in_window(cx, |window, cx| {
        scroll_bottom_in_window(window, cx);
        (
            window.find("property-identity").bounds(),
            window.find("object-property-default_value").bounds(),
        )
    });
    fill(&harness, "property-input-default_value", "invalid", cx);
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        window.render_frame(cx);
        assert_eq!(window.find("property-identity").bounds(), before.0);
        assert_eq!(
            window.find("object-property-default_value").bounds(),
            before.1
        );
        let panel = &harness.view.read(cx).dock.as_ref().unwrap().properties;
        assert_eq!(
            panel
                .read(cx)
                .field_input(schema::parameter::DEFAULT_VALUE.key)
                .read(cx)
                .value()
                .as_ref(),
            "0"
        );
    });
}
fn scroll_bottom_in_window(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    for _ in 0..3 {
        window.scroll(
            "object-properties",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                gpui_kit::px(0.),
                gpui_kit::px(-100_000.),
            )),
            cx,
        );
        window.render_frame(cx);
    }
}

#[gpui_kit::test]
fn properties_external_conflict_restores_latest_value_without_overwriting_it(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{EditorCommand, ObjectKind, PropertyValue};
    let (mut document, assets) = document_fixture::sample_document_with_parts().unwrap();
    let part = document_fixture::object(ObjectKind::Part, 101);
    document.navigate(part.clone()).unwrap();
    let harness = setup_with_document(cx, document, assets);
    fill(&harness, "property-input-name", "Local draft", cx);
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::SetObjectProperty {
                    object: part.clone(),
                    field: "name".into(),
                    value: serde_json::json!("External name"),
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        window.press("enter", cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&part).unwrap()[&schema::part::NAME.key],
            PropertyValue::Text("External name".into())
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("property-error-name").is_none());
        assert!(window.try_find("property-revert-name").is_none());
    });
    harness.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_some());
        let target = crate::properties::InspectorTarget {
            subject: crate::properties::InspectorSubject::Object { registration: None },
            scope: Default::default(),
            document: view.editor.active_id().unwrap(),
            context: zipzi_editor_core::EditingContext::Modeling,
            object: part,
        };
        let form = &view.authoring.property_forms.entries[&target];
        assert_eq!(form.fields[&schema::part::NAME.key].raw, "External name");
        assert!(!form.dirty());
    });
}

#[gpui_kit::test]
fn properties_draw_order_scrub_previews_then_commits_once_and_escape_cancels(
    cx: &mut TestAppContext,
) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    let (document, assets) = part_properties_document();
    let harness = setup_with_document(cx, document, assets);
    let origin = harness.in_window(cx, |window, cx| {
        window.activate_window();
        window.render_frame(cx);
        let origin = window
            .within("property-input-draw_order")
            .find("slide-number-input")
            .bounds()
            .center();
        press(window, origin, cx);
        origin
    });
    harness.in_window(cx, |window, cx| {
        slide(window, origin + point(px(80.), px(0.)), false, cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(part_draw_order(doc), 10.);
        assert_eq!(doc.history_lengths(), (0, 0));
    });
    harness.in_window(cx, |window, cx| {
        release(window, origin + point(px(80.), px(0.)), cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(part_draw_order(view.editor.document().unwrap()), 10.);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        press(window, origin, cx);
    });
    harness.in_window(cx, |window, cx| {
        slide(window, origin + point(px(80.), px(0.)), false, cx);
        window.press("escape", cx);
        release(window, origin + point(px(80.), px(0.)), cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(part_draw_order(view.editor.document().unwrap()), 10.);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
    });
}

#[gpui_kit::test]
fn properties_save_reverts_invalid_input_and_saves_the_visible_committed_value(
    cx: &mut TestAppContext,
) {
    let (mut document, assets) = part_properties_document();
    document.save(&assets.path().join("saved.zipzi")).unwrap();
    let harness = setup_with_document(cx, document, assets);
    fill(&harness, "property-input-draw_order", "512", cx);
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
    });
    fill(&harness, "property-input-draw_order", "-", cx);
    harness.update_view(cx, |view, window, cx| {
        view.save(false, window, cx);
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert_eq!(part_draw_order(view.editor.document().unwrap()), 512.);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
        assert!(
            !view
                .authoring
                .property_forms
                .dirty_document(view.editor.active_id().unwrap())
        );
        let saved =
            zipzi_editor_core::Document::open(view.editor.document().unwrap().path().unwrap())
                .unwrap();
        assert_eq!(part_draw_order(&saved), 512.);
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        let input = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .properties
            .read(cx)
            .field_input(schema::part::DRAW_ORDER.key);
        assert_eq!(input.read(cx).value().as_ref(), "512");
    });
}

#[gpui_kit::test]
fn properties_optional_fade_distinguishes_default_from_explicit_zero(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, PropertyValue};
    let (document, assets) = document_fixture::animation_document().unwrap();
    let motion = document
        .object_index()
        .objects
        .iter()
        .find(|info| info.reference.kind == ObjectKind::Motion)
        .unwrap()
        .reference
        .clone();
    let selection = document
        .motion_resources()
        .into_iter()
        .find(|m| m.selection.clip_id == motion.id)
        .unwrap()
        .selection;
    let harness = super::setup_function_document(cx, document, assets);
    harness.view.update(cx, |view, cx| {
        view.editor
            .select_motion(view.editor.active_id().unwrap(), selection)
            .unwrap();
        view.redraw(cx);
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click("property-custom-fade_in", cx);
        window.render_frame(cx);
        assert!(window.try_find("property-input-fade_in").is_none());
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .property_values(&motion)
                .unwrap()[&schema::motion::FADE_IN.key],
            PropertyValue::OptionalFloat(None)
        );
    });
    harness.in_window(cx, |window, cx| {
        window.click("property-custom-fade_in", cx);
        window.render_frame(cx);
        assert!(window.try_find("property-input-fade_in").is_some());
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .property_values(&motion)
                .unwrap()[&schema::motion::FADE_IN.key],
            PropertyValue::OptionalFloat(Some(0.))
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (2, 0));
    });
}

#[gpui_kit::test]
fn properties_hiding_panel_cancels_drag_and_late_release_cannot_commit(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    let (document, assets) = part_properties_document();
    let harness = setup_with_document(cx, document, assets);
    let origin = harness.in_window(cx, |window, cx| {
        window.activate_window();
        let origin = window
            .within("property-input-draw_order")
            .find("slide-number-input")
            .bounds()
            .center();
        press(window, origin, cx);
        origin
    });
    harness.in_window(cx, |window, cx| {
        slide(window, origin + point(px(80.), px(0.)), false, cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(part_draw_order(view.editor.document().unwrap()), 10.)
    });
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.dock.as_ref().unwrap().toggle(
                zipzi_editor_core::PanelKind::Properties,
                window,
                cx,
            );
            cx.notify();
        });
        window.render_frame(cx);
        release(window, origin + point(px(80.), px(0.)), cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(part_draw_order(view.editor.document().unwrap()), 0.);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        assert!(
            !view
                .authoring
                .property_forms
                .dirty_document(view.editor.active_id().unwrap())
        );
    });
}

#[gpui_kit::test]
fn invalid_input_does_not_create_a_phantom_unsaved_document_on_close(cx: &mut TestAppContext) {
    let (document, assets) = part_properties_document();
    let harness = setup_with_document(cx, document, assets);
    fill(&harness, "property-input-draw_order", "-", cx);
    harness.update_view(cx, |view, window, cx| {
        view.close_active(window, cx);
        assert!(!view.modal);
        assert!(view.editor.active_id().is_none());
    });
}

#[gpui_kit::test]
fn properties_ime_composition_does_not_submit_or_save_partial_text(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    use zipzi_editor_core::{ObjectKind, PropertyValue};
    let (mut document, assets) = document_fixture::sample_document_with_parts().unwrap();
    let part = document_fixture::object(ObjectKind::Part, 101);
    document.navigate(part.clone()).unwrap();
    let harness = setup_with_document(cx, document, assets);
    let input = harness.in_window(cx, |window, cx| {
        window.activate_window();
        window.click("property-input-name", cx);
        let panel = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .properties
            .clone();
        let input = panel.read(cx).field_input(schema::part::NAME.key);
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(Some(0..4), "名称", None, window, cx);
        });
        input
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        harness.view.update(cx, |view, cx| {
            for command in [
                zipzi_editor_core::CommandId::CreateMesh,
                zipzi_editor_core::CommandId::CreateParameter,
                zipzi_editor_core::CommandId::CreateParameterGroup,
            ] {
                view.run_command(command, window, cx);
                assert!(view.feedback.error.is_some());
                assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
            }
            view.save(false, window, cx);
            assert!(view.feedback.error.is_some());
            assert!(!view.modal);
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
            view.close_active(window, cx);
            assert!(view.editor.active_id().is_some());
            assert!(!view.modal);
            view.close(window, cx);
            assert!(view.editor.active_id().is_some());
            assert!(!view.editor.exiting());
        });
        input.update(cx, |input, cx| input.unmark_text(window, cx));
        window.press("enter", cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&part).unwrap()[&schema::part::NAME.key],
            PropertyValue::Text("名称".into())
        );
        assert_eq!(doc.history_lengths(), (1, 0));
        assert!(view.feedback.error.is_none());
    });
}

#[gpui_kit::test]
fn compact_properties_align_and_wrap_without_overflow_in_narrow_panels(cx: &mut TestAppContext) {
    use gpui_kit::{prelude::*, *};

    struct PropertyHarness(Pixels);
    impl Render for PropertyHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            crate::ui::compact::property_row(
                "draw_order",
                crate::ui::compact::property_value(
                    "a-long-identifier-01234567-89ab-cdef-0123-456789abcdef",
                ),
                cx,
            )
            .id("property-row")
            .test_support()
            .w(self.0)
        }
    }

    cx.update(gpui_kit::init);
    let (window, harness) = cx.update(|cx| {
        crate::host::open_test_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| PropertyHarness(px(360.)))
        })
        .unwrap()
    });
    for width in [360., 180., 100.] {
        cx.update_window(window, |_, window, cx| {
            harness.update(cx, |harness, cx| {
                harness.0 = px(width);
                cx.notify();
            });
            window.render_frame(cx);
            let row = window.find("property-row").bounds();
            let label = window.find("property-label-draw_order").bounds();
            let value = window.find("property-value").bounds();
            for bounds in [label, value] {
                assert!(bounds.left() >= row.left());
                assert!(bounds.right() <= row.right());
                assert!(bounds.bottom() <= row.bottom());
            }
            if width == 360. {
                assert!(value.left() >= label.right());
                assert!(value.top() < label.bottom());
            } else {
                assert!(value.top() >= label.bottom());
            }
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn switching_objects_settles_only_the_previous_objects_input(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditorCommand, ObjectKind, PropertyValue};
    let harness = setup(cx);
    let (first, second) = harness.view.read_with(cx, |view, _| {
        let first = view.editor.active_inspection().unwrap().object().unwrap();
        let second = view
            .editor
            .document()
            .unwrap()
            .object_index()
            .objects
            .iter()
            .find(|info| info.reference.kind == ObjectKind::Mesh && info.reference != first)
            .unwrap()
            .reference
            .clone();
        (first, second)
    });
    fill(
        &harness,
        "property-input-name",
        "Changed before switching",
        cx,
    );
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::Navigate(second.clone()))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.property_values(&first).unwrap()[&schema::mesh::NAME.key],
            PropertyValue::Text("Changed before switching".into())
        );
        assert_ne!(
            doc.property_values(&second).unwrap()[&schema::mesh::NAME.key],
            PropertyValue::Text("Changed before switching".into())
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
    let runtime_id = harness.view.read_with(cx, |view, _| {
        view.editor
            .document()
            .unwrap()
            .property_values(&second)
            .unwrap()[&schema::mesh::RUNTIME_ID.key]
            .clone()
    });
    fill(&harness, "property-input-runtime_id", "", cx);
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor.execute(EditorCommand::Navigate(first)).unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .property_values(&second)
                .unwrap()[&schema::mesh::RUNTIME_ID.key],
            runtime_id
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
        assert!(
            !view
                .authoring
                .property_forms
                .dirty_document(view.editor.active_id().unwrap())
        );
    });
}

#[gpui_kit::test]
fn switching_objects_during_ime_composition_does_not_publish_partial_text(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    use zipzi_editor_core::{EditorCommand, ObjectKind};
    let harness = setup(cx);
    let (first, second, name) = harness.view.read_with(cx, |view, _| {
        let first = view.editor.active_inspection().unwrap().object().unwrap();
        let doc = view.editor.document().unwrap();
        let name = doc.property_values(&first).unwrap()[&schema::mesh::NAME.key].clone();
        let second = doc
            .object_index()
            .objects
            .iter()
            .find(|info| info.reference.kind == ObjectKind::Mesh && info.reference != first)
            .unwrap()
            .reference
            .clone();
        (first, second, name)
    });
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        window.click("property-input-name", cx);
        let input = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .properties
            .read(cx)
            .field_input(schema::mesh::NAME.key);
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(Some(0..7), "预编辑", None, window, cx)
        });
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::Navigate(second))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .property_values(&first)
                .unwrap()[&schema::mesh::NAME.key],
            name
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        assert!(
            !view
                .authoring
                .property_forms
                .dirty_document(view.editor.active_id().unwrap())
        );
    });
}

#[gpui_kit::test]
fn closing_an_inactive_document_does_not_commit_the_active_property_drag(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    let (document, assets) = part_properties_document();
    let harness = setup_with_document(cx, document, assets);
    let inactive = harness.update_view(cx, |view, _, cx| {
        let active = view.editor.active_id().unwrap();
        let inactive = view.editor.new_document().unwrap();
        view.editor.activate(active).unwrap();
        view.redraw(cx);
        inactive
    });
    let origin = harness.in_window(cx, |window, cx| {
        window.activate_window();
        window.render_frame(cx);
        let origin = window
            .within("property-input-draw_order")
            .find("slide-number-input")
            .bounds()
            .center();
        press(window, origin, cx);
        origin
    });
    harness.in_window(cx, |window, cx| {
        slide(window, origin + point(px(80.), px(0.)), false, cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.close_document(inactive, window, cx);
            assert_eq!(part_draw_order(view.editor.document().unwrap()), 10.);
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        });
        release(window, origin + point(px(80.), px(0.)), cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
        assert_eq!(view.editor.document_count(), 1);
    });
}

#[gpui_kit::test]
fn form_error_routes_to_status_bar_and_clears_after_timeout(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (mut document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let parameter = ObjectRef::new(ObjectKind::Parameter, &document.parameters()[0].id);
    document.navigate(parameter).unwrap();
    let harness = setup_with_document(cx, document, assets);

    harness.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none());
    });

    // Enter an invalid value that violates parameter range (min 999 > max 100)
    fill(&harness, "property-input-minimum", "999", cx);
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        window.render_frame(cx);
    });

    // Form does NOT cache the error, input restores baseline committed value, and edit_error is set
    harness.view.read_with(cx, |view, _| {
        let form = view
            .authoring
            .property_forms
            .entries
            .values()
            .find(|form| form.fields.contains_key(&schema::parameter::MINIMUM.key))
            .unwrap();
        assert_eq!(form.fields[&schema::parameter::MINIMUM.key].raw, "0");
        assert!(!form.fields[&schema::parameter::MINIMUM.key].dirty());
        assert!(view.feedback.error.is_some());
    });

    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("app-status-message").is_some());
    });

    // Advance clock past the status message timeout
    cx.background_executor
        .advance_clock(crate::EditorView::STATUS_MESSAGE_TIMEOUT);
    cx.run_until_parked();

    // Status message / edit error is cleared
    harness.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none());
        assert!(view.feedback.message.is_empty());
    });

    // Test set_status_message
    harness.update_view(cx, |view, _, cx| {
        view.set_status_message("Temporary notification", cx);
    });

    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.feedback.message, "Temporary notification");
        assert!(view.feedback.error.is_none());
    });

    cx.background_executor
        .advance_clock(crate::EditorView::STATUS_MESSAGE_TIMEOUT);
    cx.run_until_parked();

    harness.view.read_with(cx, |view, _| {
        assert!(view.feedback.message.is_empty());
        assert!(view.feedback.error.is_none());
    });
}

#[gpui_kit::test]
fn document_properties_exclude_import_export_settings(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_parts().unwrap();
    let source_canvas = document.source_canvas();
    assert!(source_canvas.is_some());
    let export_settings = document.export_settings();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.run_command(zipzi_editor_core::CommandId::Deselect, window, cx);
        });
        window.render_frame(cx);
        assert_eq!(window.find("property-title-type").label(), Some("Document"));
        window.click("property-group-$details", cx);
        window.render_frame(cx);
        for field in [
            "export_settings.pixels_per_unit",
            "export_settings.padding_fraction",
            "export_settings.padding_pixels",
            "export_settings.minimum_extent",
            "export_settings.bounds",
            "source_canvas.width",
            "source_canvas.height",
            "source_canvas.origin.x",
            "source_canvas.origin.y",
            "source_canvas.pixels_per_unit",
            "source_canvas.flag",
        ] {
            assert!(window.try_find(format!("property-input-{field}")).is_none());
            assert!(
                window
                    .try_find(format!("object-property-{field}"))
                    .is_none()
            );
        }
    });
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert_eq!(document.source_canvas(), source_canvas);
        assert_eq!(document.export_settings(), export_settings);
        assert_eq!(document.history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn inspection_lock_keeps_editing_the_pinned_object_and_unlock_follows_selection(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{EditorCommand, ObjectKind, PropertyValue};
    let harness = setup(cx);
    let (first, second) = harness.view.read_with(cx, |view, _| {
        let first = view.editor.active_inspection().unwrap().object().unwrap();
        let second = view
            .editor
            .document()
            .unwrap()
            .object_index()
            .objects
            .iter()
            .find(|info| info.reference.kind == ObjectKind::Mesh && info.reference != first)
            .unwrap()
            .reference
            .clone();
        (first, second)
    });
    harness.in_window(cx, |window, cx| {
        window.click("property-inspection-lock", cx);
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::Navigate(second.clone()))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
    });
    fill(&harness, "property-input-name", "Pinned mesh", cx);
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("property-title-name").label(),
            Some("Pinned mesh")
        );
    });
    harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.context().inspected.as_ref(), Some(&second));
        assert_eq!(
            doc.property_values(&first).unwrap()[&schema::mesh::NAME.key],
            PropertyValue::Text("Pinned mesh".into())
        );
        assert_ne!(
            doc.property_values(&second).unwrap()[&schema::mesh::NAME.key],
            PropertyValue::Text("Pinned mesh".into())
        );
    });
    let second_name = harness.view.read_with(cx, |view, _| {
        view.editor
            .document()
            .unwrap()
            .object_index()
            .name(&second)
            .to_string()
    });
    harness.in_window(cx, |window, cx| {
        window.click("property-inspection-lock", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("property-title-name").label(),
            Some(second_name.as_str())
        );
        // A layout round trip keeps the inspector pin on the same target.
        window.click("property-inspection-lock", cx);
        harness.view.update(cx, |view, cx| {
            view.editor
                .set_workspace(zipzi_editor_core::LayoutTemplate::Animation)
                .unwrap();
            view.editor
                .set_workspace(zipzi_editor_core::LayoutTemplate::Modeling)
                .unwrap();
            view.editor
                .execute(EditorCommand::Navigate(first.clone()))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("property-title-name").label(),
            Some(second_name.as_str())
        );
        window.click("property-inspection-lock", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("property-title-name").label(),
            Some("Pinned mesh")
        );
    });
}

#[gpui_kit::test]
fn inspection_lock_clears_when_object_is_deleted_or_document_changes(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};
    let (mut document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let parameter = ObjectRef::new(ObjectKind::Parameter, &document.parameters()[0].id);
    document.navigate(parameter.clone()).unwrap();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.click("property-inspection-lock", cx);
        harness.view.update(cx, |view, cx| {
            let expected_version = view.editor.document().unwrap().parameter_model_revision();
            view.editor
                .execute(EditorCommand::DeleteParameter {
                    id: parameter.id.clone(),
                    expected_version,
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        assert_eq!(window.find("property-title-type").label(), Some("Document"));
        // Undo restores the object, but must not restore its former inspector pin.
        harness.view.update(cx, |view, cx| {
            view.editor.execute(EditorCommand::Undo).unwrap();
            view.editor
                .execute(EditorCommand::Navigate(parameter.clone()))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            let document_object = view
                .editor
                .document()
                .unwrap()
                .object_index()
                .objects
                .iter()
                .find(|info| info.reference.kind == ObjectKind::Document)
                .unwrap()
                .reference
                .clone();
            view.editor
                .execute(EditorCommand::Navigate(document_object))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        assert_eq!(window.find("property-title-type").label(), Some("Document"));
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::Navigate(parameter.clone()))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        window.click("property-inspection-lock", cx);
        harness.view.update(cx, |view, cx| {
            let previous = view.editor.active_id().unwrap();
            view.editor.new_document().unwrap();
            view.editor.activate(previous).unwrap();
            let document_object = view
                .editor
                .document()
                .unwrap()
                .object_index()
                .objects
                .iter()
                .find(|info| info.reference.kind == ObjectKind::Document)
                .unwrap()
                .reference
                .clone();
            view.editor
                .execute(EditorCommand::Navigate(document_object))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        assert_eq!(window.find("property-title-type").label(), Some("Document"));
    });
}

#[gpui_kit::test]
fn inspection_lock_can_pin_and_unpin_readonly_objects(cx: &mut TestAppContext) {
    let harness = setup(cx);
    harness.in_window(cx, |window, cx| {
        window.click("property-inspection-lock", cx);
        harness.view.update(cx, |view, cx| {
            let object = view.editor.active_inspection().unwrap().object().unwrap();
            view.editor
                .execute(zipzi_editor_core::EditorCommand::SetObjectsLocked {
                    objects: vec![object],
                    locked: true,
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        window.click("property-inspection-lock", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("property-inspection-lock").checked(),
            Some(false)
        );
        window.click("property-inspection-lock", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("property-inspection-lock").checked(),
            Some(true)
        );
    });
}

#[gpui_kit::test]
fn inspection_lock_survives_save_and_transient_editing_barriers(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditingLifecycle, EditorCommand, ObjectKind};
    let harness = setup(cx);
    let pinned_name = harness.view.read_with(cx, |view, _| {
        let object = view.editor.active_inspection().unwrap().object().unwrap();
        view.editor
            .document()
            .unwrap()
            .object_index()
            .name(&object)
            .to_owned()
    });
    harness.in_window(cx, |window, cx| {
        window.click("property-inspection-lock", cx);
        harness.view.update(cx, |view, cx| {
            let object = view
                .editor
                .document()
                .unwrap()
                .object_index()
                .objects
                .iter()
                .find(|info| info.reference.kind == ObjectKind::Document)
                .unwrap()
                .reference
                .clone();
            view.editor
                .execute(EditorCommand::Navigate(object))
                .unwrap();
            let id = view.editor.active_id().unwrap();
            view.editor
                .end_editing(id, EditingLifecycle::BlockingUi)
                .unwrap();
            view.editor
                .end_editing(id, EditingLifecycle::WindowDeactivated)
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("property-inspection-lock").checked(),
            Some(true)
        );
    });
    // Exercise the actual ownership transfer: no Document is available while saving.
    let path = harness._assets.path().join("pinned-save.zipzi");
    let task = harness.view.update(cx, |view, cx| {
        let task = view
            .editor
            .prepare_save(view.editor.active_id().unwrap(), &path, false)
            .unwrap();
        view.redraw(cx);
        task
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("property-inspection-lock").checked(),
            Some(true)
        );
    });
    let mut completion = task.run();
    harness.view.update(cx, |view, cx| {
        view.editor.finish_save(&mut completion).unwrap();
        view.redraw(cx);
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("property-inspection-lock").checked(),
            Some(true)
        );
        assert_eq!(
            window.find("property-title-name").label(),
            Some(pinned_name.as_str())
        );
        window.click("property-inspection-lock", cx);
        window.render_frame(cx);
        assert_eq!(window.find("property-title-type").label(), Some("Document"));
    });
}

#[gpui_kit::test]
fn bone_properties_offer_independent_xy_and_uv_sources_and_show_restrictions(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{ObjectKind, ObjectRef, SceneObjectType as Kind};
    let (mut doc, assets, root) = bone_document();
    let mut add = |name: &str, kind, parents: &[ObjectRef]| {
        let plan = doc
            .plan_scene_object_creation(kind, name.into(), parents)
            .unwrap();
        doc.execute_scene_object_creation(&plan)
            .unwrap()
            .suggested_selection[0]
            .clone()
    };
    let child = add("Dependent", Kind::Bone, std::slice::from_ref(&root));
    let surface = add("Ribbon", Kind::Warp, &[]);
    let pivot = add("Tip pivot", Kind::Bone, std::slice::from_ref(&surface));
    doc.navigate(root.clone()).unwrap();
    let choices = (crate::properties::provider(ObjectKind::Bone).choices)(
        &doc,
        &root,
        schema::bone::SURFACE.key,
    )
    .unwrap();
    assert!(
        !choices
            .iter()
            .any(|c| c.value == child.id || c.value == root.id)
    );
    assert!(
        choices
            .iter()
            .any(|c| c.value == surface.id && c.label.contains("UV"))
    );
    assert!(
        choices
            .iter()
            .any(|c| c.value == pivot.id && c.label.contains("XY"))
    );
    let h = setup_with_document(cx, doc, assets);
    choose_reference(&h, "property-select-surface", "Tip pivot", cx);
    let model = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().skeletal_document());
    let anchor = model
        .bone(&root.id)
        .unwrap()
        .surface_anchor
        .as_ref()
        .unwrap();
    assert_eq!(
        anchor.source,
        zipzi_core::SpaceParentId::Bone(pivot.id.clone())
    );
    assert_eq!(anchor.point, [0.; 2]);
    h.view.update(cx, |v, cx| {
        v.editor
            .execute(zipzi_editor_core::EditorCommand::SelectObject(pivot))
            .unwrap();
        cx.notify();
    });
    show(&h, "object-property-bone-restriction", cx);
    h.in_window(cx, |w, _| {
        assert!(w.find("object-property-bone-restriction").visible());
        assert_eq!(
            w.find("property-toggle-motion_space").disabled(),
            Some(true)
        );
        assert_eq!(w.find("property-select-surface").disabled(), Some(true));
    });
}
