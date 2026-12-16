use super::super::{
    document_fixture, setup_with_document,
    slide_number_input::{press, release, slide},
};
use gpui_kit::{AppContext as _, TestAppContext, point, px, test::TestWindowExt};
use zipzi_editor_core::{PaletteProjection, SceneObjectType};

#[derive(Clone, Copy)]
enum BoneInput {
    Canvas,
    Properties,
    SetupProperties,
}

#[gpui_kit::test]
fn modeling_bone_keyform_moves_keep_owner_and_properties_retained_and_update_inputs_in_place(
    cx: &mut TestAppContext,
) {
    check_bone_drag(BoneInput::Canvas, cx);
}

#[gpui_kit::test]
fn modeling_bone_keyform_properties_x_scrub_keeps_unrelated_views_retained(
    cx: &mut TestAppContext,
) {
    check_bone_drag(BoneInput::Properties, cx);
}

#[gpui_kit::test]
fn modeling_bone_setup_properties_x_scrub_keeps_unrelated_views_retained(cx: &mut TestAppContext) {
    check_bone_drag(BoneInput::SetupProperties, cx);
}

fn check_bone_drag(input: BoneInput, cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{
        EditorCommand, ObjectKind, ObjectRef, ParameterKeyformAction, PropertyScope,
    };

    let (document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let parameter_id = document.parameters()[0].id.clone();
    let h = setup_with_document(cx, document, assets);
    let binding_id = h.view.update(cx, |view, cx| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        let doc_id = view.editor.active_id().unwrap();
        let plan = view
            .editor
            .plan_scene_object_creation_in(
                PaletteProjection::Organization,
                SceneObjectType::Bone,
                "HeroBone".into(),
                &[],
            )
            .unwrap();
        view.editor
            .execute_scene_object_creation(doc_id, &plan)
            .unwrap();
        let bone_id = view
            .editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone_order()[0]
            .clone();
        let bone_obj = ObjectRef::new(ObjectKind::Bone, &bone_id);
        view.editor
            .execute(EditorCommand::SelectObjects(vec![bone_obj.clone()]))
            .unwrap();
        if matches!(input, BoneInput::SetupProperties) {
            view.redraw(cx);
            return None;
        }
        view.editor
            .open_character_axis(doc_id, &parameter_id)
            .unwrap();
        view.editor
            .inspect_authoring_object(doc_id, bone_obj.clone())
            .unwrap();
        view.editor
            .execute(EditorCommand::EditSelectedParameterKeyforms {
                parameter_id: parameter_id.clone(),
                action: ParameterKeyformAction::AddEndpointsAndMidpoint,
            })
            .unwrap();
        view.editor
            .execute(EditorCommand::SetPreviewParameter {
                parameter_id: parameter_id.clone(),
                value: 0.0,
            })
            .unwrap();
        let binding_id = match view.editor.document().unwrap().property_scope(&bone_obj) {
            PropertyScope::BoneKeyform { binding, .. } => binding,
            other => panic!("expected BoneKeyform scope, got {other:?}"),
        };
        view.redraw(cx);
        Some(binding_id)
    });

    let deliver_modeling =
        |view: &mut crate::EditorView,
         window: Option<&mut gpui_kit::Window>,
         cx: &mut gpui_kit::Context<crate::EditorView>| {
            let request = view
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .expect("modeling preview request");
            view.receive_viewport_frame_in(
                crate::preview::Frame {
                    binding: Some(request.binding),
                    trace_id: request.trace_id,
                    revision: request.revision,
                    canvas: request.canvas,
                    animation: None,
                    stats: (0, 0, 0),
                    image: Ok(crate::preview::test_image()),
                },
                window,
                cx,
            );
        };

    if matches!(input, BoneInput::SetupProperties) {
        super::super::scene_creation_commands::expand_bone_section(
            &h,
            crate::properties::bone::TRANSFORM_SECTION,
            cx,
        );
    }
    if !matches!(input, BoneInput::Canvas) {
        super::super::properties::show(&h, "property-input-x", cx);
    }
    let origin = cx
        .update_window(h.window, |_, window, cx| {
            window.activate_window();
            window.render_frame(cx);
            h.view.update(cx, |view, cx| {
                view.request_preview_for_input(0);
                deliver_modeling(view, Some(window), cx);
            });
            window.render_frame(cx);
            match input {
                BoneInput::Canvas => {
                    let bone = h.view.read(cx).editor.overlay().bones[0].clone();
                    window.find("canvas-body").bounds().origin
                        + point(px(bone.origin.x), px(bone.origin.y))
                }
                BoneInput::Properties | BoneInput::SetupProperties => window
                    .within("property-input-x")
                    .find("slide-number-input")
                    .bounds()
                    .center(),
            }
        })
        .unwrap();
    let position = |step: usize| origin + point(px(8. * step as f32), px(0.));
    let candidate_x = |view: &crate::EditorView| {
        let model = view.editor.document().unwrap().skeletal_document();
        let Some(binding_id) = &binding_id else {
            return model.bone(&model.bone_order()[0]).unwrap().setup.x;
        };
        let zipzi_core::SceneTrack::Bone { keyforms, .. } =
            &model.scene_binding(binding_id).unwrap().track
        else {
            panic!("expected bone keyforms");
        };
        keyforms
            .iter()
            .find(|form| form.keys[0].abs() < 1e-6)
            .unwrap()
            .local
            .x
    };
    let original_x = h.view.read_with(cx, |view, _| candidate_x(view));
    let layout_ids = |view: &crate::EditorView| {
        let state = view.editor.document().unwrap().skeletal_document();
        (
            state.evaluation_layout_id(),
            state.canvas_topology_id(),
            std::ptr::from_ref(state.prepared_rig().unwrap().unwrap()),
        )
    };
    let (baseline_layout, history) = h.view.read_with(cx, |view, _| {
        (
            layout_ids(view),
            view.editor.document().unwrap().history_lengths(),
        )
    });
    let start = |cx: &mut TestAppContext| {
        cx.update_window(h.window, |_, window, cx| {
            press(window, origin, cx);
            slide(window, position(2), false, cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    start(cx);
    cx.update_window(h.window, |_, window, cx| {
        h.view
            .update(cx, |view, cx| deliver_modeling(view, Some(window), cx));
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();

    // Flush deferred invalidations from entering the gesture before counting value-only moves.
    cx.update_window(h.window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let (properties, status_bar) = h.view.read_with(cx, |view, _| {
        let dock = view.dock.as_ref().unwrap();
        (dock.properties.clone(), view.feedback.bar.clone())
    });
    let owner_notifications = Rc::new(Cell::new(0));
    let seen = owner_notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    let props_notifications = Rc::new(Cell::new(0));
    let seen_props = props_notifications.clone();
    let _observe_props = cx.update(|cx| {
        cx.observe(&properties, move |_, _| {
            seen_props.set(seen_props.get() + 1)
        })
    });
    let props_before = properties.read_with(cx, |p, _| p.work_counts());
    let status_before = status_bar.read_with(cx, |s, _| s.renders());
    let mut last_x = h.view.read_with(cx, |view, _| candidate_x(view));
    let mut last_origin = h
        .view
        .read_with(cx, |view, _| view.editor.overlay().bones[0].origin.x);
    for step in 3..=8 {
        cx.update_window(h.window, |_, window, cx| {
            slide(window, position(step), false, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(h.window, |_, window, cx| {
            h.view
                .update(cx, |view, cx| deliver_modeling(view, Some(window), cx));
            window.draw(cx).clear(cx);
            let view = h.view.read(cx);
            let x = candidate_x(view);
            let visible_x = view.editor.overlay().bones[0].origin.x;
            assert_ne!(x, last_x, "bone keyform X did not advance at step {step}");
            assert_ne!(
                visible_x, last_origin,
                "presented bone did not move at step {step}"
            );
            if binding_id.is_some() {
                assert_eq!(layout_ids(view), baseline_layout);
            } else {
                assert_eq!(layout_ids(view).1, baseline_layout.1);
            }
            assert_eq!(view.editor.document().unwrap().history_lengths(), history);
            let target = crate::properties::target(&view.editor).unwrap();
            let field = &view.authoring.property_forms.entries[&target].fields
                [&zipzi_editor_core::property::bone::X.key];
            assert!((field.parsed.as_ref().unwrap().number().unwrap() - f64::from(x)).abs() < 1e-3);
            let expected_baseline = match input {
                BoneInput::Canvas => x,
                BoneInput::Properties | BoneInput::SetupProperties => original_x,
            };
            assert!((field.baseline.number().unwrap() - f64::from(expected_baseline)).abs() < 1e-3);
            let displayed = properties
                .read(cx)
                .field_input(zipzi_editor_core::property::bone::X.key);
            let displayed_x = displayed.read(cx).value().parse::<f32>().unwrap();
            assert!(
                (displayed_x - x).abs() < 1e-3,
                "X control did not follow the candidate"
            );
            last_x = x;
            last_origin = visible_x;
        })
        .unwrap();
    }
    cx.run_until_parked();

    assert_eq!(
        owner_notifications.get(),
        0,
        "continuous Modeling bone keyform drag notified EditorView"
    );
    assert_eq!(
        props_notifications.get(),
        0,
        "continuous Modeling bone keyform drag notified PropertiesPanel instead of syncing inputs in place"
    );
    let props_after = properties.read_with(cx, |p, _| p.work_counts());
    let status_after = status_bar.read_with(cx, |s, _| s.renders());
    assert_eq!(
        (props_after.0, props_after.1),
        (props_before.0, props_before.1),
        "PropertiesPanel rebuilt projections or choices during continuous bone keyform drag"
    );
    assert_eq!(
        status_after, status_before,
        "StatusBar re-rendered during continuous bone keyform drag"
    );
    cx.update_window(h.window, |_, window, cx| {
        release(window, position(8), cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.update(cx, |view, cx| {
        assert_eq!(
            view.editor.document().unwrap().history_lengths().0,
            history.0 + 1
        );
        assert_eq!(candidate_x(view), last_x);
        view.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(candidate_x(view), original_x);
        assert_eq!(
            view.editor.document().unwrap().history_lengths().0,
            history.0
        );
        view.redraw(cx);
    });
    cx.update_window(h.window, |_, window, cx| {
        h.view
            .update(cx, |view, cx| deliver_modeling(view, Some(window), cx));
        window.render_frame(cx);
    })
    .unwrap();
    let before_cancel = h.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().history_lengths()
    });
    start(cx);
    assert_ne!(
        h.view.read_with(cx, |view, _| candidate_x(view)),
        original_x
    );
    cx.update_window(h.window, |_, window, cx| {
        window.press("escape", cx);
        release(window, position(2), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        let view = h.view.read(cx);
        assert_eq!(candidate_x(view), original_x);
        assert_eq!(
            view.editor.document().unwrap().history_lengths(),
            before_cancel
        );
        assert!(!view.editor.document().unwrap().has_pending_edit());
        let field = properties
            .read(cx)
            .field_input(zipzi_editor_core::property::bone::X.key);
        assert!((field.read(cx).value().parse::<f32>().unwrap() - original_x).abs() < 1e-3);
    })
    .unwrap();
}
