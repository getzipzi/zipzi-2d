use super::super::{
    document_fixture, setup_with_document,
    slide_number_input::{press, press_with_modifiers, release, slide},
};
use gpui_kit::{TestAppContext, point, px, test::TestWindowExt};
use zipzi_editor_core::{PaletteProjection, SceneObjectType};

#[derive(Clone, Copy, Debug)]
enum BoneInput {
    Canvas,
    Warp,
    Split,
    Keyboard,
    SetupKeyboard,
    KeepChildren,
    Auto,
    Scalar,
    Properties,
    SetupProperties,
}

#[gpui_kit::test]
fn primary_setup_drag_preserves_children_and_reuses_the_pose_preview(cx: &mut TestAppContext) {
    check_bone_drag(BoneInput::KeepChildren, cx)
}

#[gpui_kit::test]
fn parameter_canvas_bone_adds_first_key_on_release(cx: &mut TestAppContext) {
    check_bone_drag(BoneInput::Auto, cx)
}

#[gpui_kit::test]
fn parameter_canvas_bone_drags_local_x_curve(cx: &mut TestAppContext) {
    check_bone_drag(BoneInput::Scalar, cx)
}

#[gpui_kit::test]
fn modeling_bone_keyform_moves_keep_owner_and_properties_retained_and_update_inputs_in_place(
    cx: &mut TestAppContext,
) {
    check_bone_drag(BoneInput::Canvas, cx);
}

#[gpui_kit::test]
fn warp_child_keeps_its_table_and_pose_preview_during_pivot_drag(cx: &mut TestAppContext) {
    check_bone_drag(BoneInput::Warp, cx)
}

#[gpui_kit::test]
fn split_pivot_tables_drag_both_coordinates_with_one_preview(cx: &mut TestAppContext) {
    check_bone_drag(BoneInput::Split, cx);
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

#[gpui_kit::test]
fn bone_transform_keyboard_parameter_preview(cx: &mut TestAppContext) {
    check_bone_drag(BoneInput::Keyboard, cx)
}

#[gpui_kit::test]
fn bone_transform_keyboard_setup_preview(cx: &mut TestAppContext) {
    check_bone_drag(BoneInput::SetupKeyboard, cx)
}

fn check_bone_drag(input: BoneInput, cx: &mut TestAppContext) {
    use gpui_kit::{Focusable, InputEvent as _, KeyDownEvent, KeyUpEvent, Keystroke};
    use std::{cell::Cell, rc::Rc};
    let keep = matches!(input, BoneInput::KeepChildren);
    let keyboard = matches!(input, BoneInput::Keyboard | BoneInput::SetupKeyboard);
    let arrow = |is_held| {
        KeyDownEvent {
            keystroke: Keystroke::parse("right").unwrap(),
            is_held,
            prefer_character_input: false,
        }
        .to_platform_input()
    };
    let key_up = || {
        KeyUpEvent {
            keystroke: Keystroke::parse("right").unwrap(),
        }
        .to_platform_input()
    };
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef, SamplingAction};

    let (document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let parameter_id = document.parameters()[0].id.clone();
    let h = setup_with_document(cx, document, assets);
    if keyboard {
        cx.update(super::super::shortcuts::bind_bone_transforms);
    }
    let binding_id = h.view.update(cx, |view, cx| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        let doc_id = view.editor.active_id().unwrap();
        let parent = if matches!(input, BoneInput::Warp) {
            let plan = view
                .editor
                .plan_scene_object_creation_in(
                    PaletteProjection::Organization,
                    SceneObjectType::Warp,
                    "Face".into(),
                    &[],
                )
                .unwrap();
            view.editor
                .execute_scene_object_creation(doc_id, &plan)
                .unwrap()
                .suggested_selection
        } else {
            vec![]
        };
        let plan = view
            .editor
            .plan_scene_object_creation_in(
                PaletteProjection::Organization,
                SceneObjectType::Bone,
                "HeroBone".into(),
                &parent,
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
        if keep {
            let child = view
                .editor
                .plan_scene_object_creation_in(
                    PaletteProjection::Skeleton,
                    SceneObjectType::Bone,
                    "Child".into(),
                    std::slice::from_ref(&bone_obj),
                )
                .unwrap();
            view.editor
                .execute_scene_object_creation(doc_id, &child)
                .unwrap();
        }
        view.editor
            .execute(EditorCommand::SelectObjects(vec![bone_obj.clone()]))
            .unwrap();
        if matches!(
            input,
            BoneInput::SetupProperties | BoneInput::SetupKeyboard | BoneInput::KeepChildren
        ) {
            view.redraw(cx);
            return None;
        }
        view.editor
            .open_character_axis(doc_id, &parameter_id)
            .unwrap();
        view.editor
            .inspect_authoring_object(doc_id, bone_obj.clone())
            .unwrap();
        let doc = view.editor.document().unwrap();
        if matches!(input, BoneInput::Auto | BoneInput::Scalar) {
            if matches!(input, BoneInput::Scalar) {
                let source = doc.parameter_timeline().unwrap().source();
                view.editor
                    .add_parameter_property(
                        doc_id,
                        source,
                        &zipzi_editor_core::TimelineChannelId::Property(
                            zipzi_core::function::PropertyKey::Bone {
                                bone: bone_id,
                                channel: zipzi_core::skeleton::BoneChannel::X,
                            },
                        ),
                    )
                    .unwrap();
                view.editor.locate_function_input(doc_id, 0.5).unwrap();
            }
            view.redraw(cx);
            return None;
        }
        let plan = doc
            .plan_parameter_sampling(
                doc.parameter_timeline().unwrap().source(),
                &doc.context().selections,
                SamplingAction::Three,
            )
            .unwrap();
        view.editor
            .execute_parameter_sampling(doc_id, &plan)
            .unwrap();
        view.editor
            .execute(EditorCommand::SetPreviewParameter {
                parameter_id: parameter_id.clone(),
                value: 0.0,
            })
            .unwrap();
        if matches!(input, BoneInput::Split) {
            use zipzi_core::function::FunctionEdit;
            let doc = view.editor.document().unwrap();
            let scope = doc.property_scope(&bone_obj);
            let x = scope.group("x").unwrap().binding.clone();
            let application = format!("{x}/y");
            let plan = doc
                .plan_function(FunctionEdit::IsolateColumn {
                    application: application.clone(),
                })
                .unwrap();
            view.editor.execute_function(doc_id, &plan).unwrap();
            let doc = view.editor.document().unwrap();
            let y = doc
                .property_scope(&bone_obj)
                .group("y")
                .unwrap()
                .binding
                .clone();
            assert_ne!(x, y);
            let axis_id = doc.skeletal_document().scene_binding(&y).unwrap().axes[0]
                .id
                .clone();
            let edit = FunctionEdit::EditColumnLayout {
                application,
                operation: zipzi_core::document::GridOperation::InsertSample {
                    axis_id,
                    id: uuid::Uuid::new_v4().to_string(),
                    value: 0.25,
                },
            };
            let add = doc.plan_function(edit).unwrap();
            view.editor.execute_function(doc_id, &add).unwrap();
        }
        let binding_id = view
            .editor
            .document()
            .unwrap()
            .property_scope(&bone_obj)
            .group("x")
            .unwrap()
            .binding
            .clone();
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

    if matches!(
        input,
        BoneInput::SetupProperties
            | BoneInput::SetupKeyboard
            | BoneInput::KeepChildren
            | BoneInput::Scalar
            | BoneInput::Auto
    ) {
        super::super::scene_creation_commands::expand_bone_section(
            &h,
            crate::properties::bone::TRANSFORM_SECTION,
            cx,
        );
    }
    if matches!(input, BoneInput::Split) {
        super::super::properties::show(&h, "property-input-y", cx);
    }
    if matches!(input, BoneInput::Properties | BoneInput::SetupProperties) {
        super::super::properties::show(&h, "property-input-x", cx);
    }
    let origin = h.in_window(cx, |window, cx| {
        window.activate_window();
        window.render_frame(cx);
        h.view.update(cx, |view, cx| {
            view.request_preview_for_input(0);
            deliver_modeling(view, Some(window), cx);
        });
        window.render_frame(cx);
        match input {
            BoneInput::Keyboard
            | BoneInput::SetupKeyboard
            | BoneInput::KeepChildren
            | BoneInput::Canvas
            | BoneInput::Warp
            | BoneInput::Split
            | BoneInput::Auto
            | BoneInput::Scalar => {
                let bone = h.editor(cx).overlay().bones[0].clone();
                window.find("canvas-body").bounds().origin
                    + point(px(bone.origin.x), px(bone.origin.y))
            }
            BoneInput::Properties | BoneInput::SetupProperties => window
                .within("property-input-x")
                .find("slide-number-input")
                .bounds()
                .center(),
        }
    });
    let position = |step: usize| {
        origin
            + point(
                px(8. * step as f32),
                px(if matches!(input, BoneInput::Split) {
                    3. * step as f32
                } else {
                    0.
                }),
            )
    };
    let candidate_y = |view: &crate::EditorView| {
        let model = view.editor.document().unwrap().skeletal_document();
        let key = zipzi_core::function::PropertyKey::Bone {
            bone: model.bone_order()[0].clone(),
            channel: zipzi_core::skeleton::BoneChannel::Y,
        };
        let grid = model.binding_for_property(&key).unwrap();
        assert_eq!(grid.axes[0].keys.len(), 4);
        let slot = grid.axes[0]
            .keys
            .iter()
            .position(|v| v.abs() < 1e-6)
            .unwrap();
        grid.track
            .properties()
            .unwrap()
            .bone_local(slot, Default::default())
            .unwrap()
            .y
    };
    let original_y = matches!(input, BoneInput::Split)
        .then(|| h.view.read_with(cx, |view, _| candidate_y(view)));
    let mut last_y = original_y;
    let candidate_x = |view: &crate::EditorView| {
        let model = view.editor.document().unwrap().skeletal_document();
        if matches!(input, BoneInput::Auto | BoneInput::Scalar) {
            return zipzi_core::evaluation::sample_bone_base(&model, |_| {
                Some(if matches!(input, BoneInput::Auto) {
                    0.
                } else {
                    0.5
                })
            })
            .unwrap()[0]
                .x;
        }
        let Some(binding_id) = &binding_id else {
            return model.bone(&model.bone_order()[0]).unwrap().setup.x;
        };
        let binding = model.scene_binding(binding_id).unwrap();
        let index = binding.axes[0]
            .keys
            .iter()
            .position(|k| k.abs() < 1e-6)
            .unwrap();
        binding
            .track
            .properties()
            .unwrap()
            .bone_local(index, Default::default())
            .unwrap()
            .x
    };
    let original_x = h.view.read_with(cx, |view, _| candidate_x(view));
    let child_local = |view: &crate::EditorView| {
        let model = view.editor.document().unwrap().skeletal_document();
        let child = model.bone(&model.bone_order()[1]).unwrap();
        assert_eq!(child.parent_bone(), Some(model.bone_order()[0].as_str()));
        child.setup.x
    };
    let child = keep.then(|| {
        h.view.read_with(cx, |view, _| {
            (child_local(view), view.editor.overlay().bones[1].origin)
        })
    });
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
        h.in_window(cx, |window, cx| {
            if keyboard {
                let view = h.view.read(cx);
                let binding = view.editor.primary_viewport_binding().unwrap();
                let focus = view
                    .viewport_surface(binding.viewport, cx)
                    .unwrap()
                    .read(cx)
                    .focus_handle(cx);
                window.focus(&focus, cx);
                window.press("t", cx);
                assert_eq!(
                    h.editor(cx).bone_transform(binding),
                    Some(zipzi_editor_core::BoneTransform::Translate)
                );
                window.dispatch_event(arrow(false), cx);
                assert_eq!(candidate_x(h.view.read(cx)), original_x + 1.);
                window.press("c", cx);
                window.press("k", cx);
                window.press("up", cx);
                assert!(h.editor(cx).current_viewport_interaction().is_some());
            } else {
                if keep {
                    press_with_modifiers(
                        window,
                        origin,
                        gpui_kit::Modifiers {
                            platform: cfg!(target_os = "macos"),
                            control: !cfg!(target_os = "macos"),
                            ..Default::default()
                        },
                        cx,
                    );
                    assert!(h.editor(cx).canvas_keeps_bone_children());
                } else {
                    press(window, origin, cx);
                }
                slide(window, position(2), false, cx);
            }
        });
        cx.run_until_parked();
    };
    start(cx);
    h.in_window(cx, |window, cx| {
        h.view
            .update(cx, |view, cx| deliver_modeling(view, Some(window), cx));
        window.render_frame(cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();

    // Flush deferred invalidations from entering the gesture before counting value-only moves.
    h.in_window(cx, |window, cx| window.draw(cx).clear(cx));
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
    // Optional CPU probe. Repeat the same six positions after warm-up and
    // keep the per-move correctness assertions outside the timed intervals.
    let timed = matches!(
        input,
        BoneInput::Canvas | BoneInput::Warp | BoneInput::Split | BoneInput::KeepChildren
    ) && std::env::var_os("ZIPZI_BONE_DRAG_TIMING").is_some();
    let mut dispatch = Vec::with_capacity(if timed { 120 } else { 0 });
    let mut draws = Vec::with_capacity(dispatch.capacity());
    for (index, step) in (3..=8)
        .cycle()
        .take(if timed { 126 } else { 6 })
        .enumerate()
    {
        let start = (index >= 6).then(std::time::Instant::now);
        h.in_window(cx, |window, cx| {
            if keyboard {
                window.dispatch_event(arrow(true), cx);
            } else {
                slide(window, position(step), false, cx);
            }
        });
        cx.run_until_parked();
        if let Some(start) = start {
            dispatch.push(start.elapsed().as_nanos());
        }
        h.in_window(cx, |window, cx| {
            h.view
                .update(cx, |view, cx| deliver_modeling(view, Some(window), cx));
            window.draw(cx).clear(cx);
            if let Some(start) = start {
                draws.push(start.elapsed().as_nanos());
            }
            let view = h.view.read(cx);
            let x = candidate_x(view);
            if let Some(last) = last_y {
                let y = candidate_y(view);
                assert_ne!(last, y);
                let input = properties
                    .read(cx)
                    .field_input(zipzi_editor_core::property::bone::Y.key);
                assert!((input.read(cx).value().parse::<f64>().unwrap() - y).abs() < 1e-3);
                last_y = Some(y);
            }
            if let Some((local, origin)) = child {
                assert!(view.editor.canvas_keeps_bone_children());
                assert!((child_local(view) + x - local - original_x).abs() < 1e-4);
                assert_eq!(view.editor.overlay().bones[1].origin, origin);
            }
            let visible_x = view.editor.overlay().bones[0].origin.x;
            if keyboard {
                assert_eq!(x, last_x + 1.);
            }
            assert_ne!(x, last_x, "bone keyform X did not advance at step {step}");
            assert_ne!(
                visible_x, last_origin,
                "presented bone did not move at step {step}"
            );
            if binding_id.is_some() {
                assert_eq!(layout_ids(view), baseline_layout);
            } else if matches!(
                input,
                BoneInput::SetupProperties | BoneInput::SetupKeyboard | BoneInput::KeepChildren
            ) {
                assert_eq!(layout_ids(view).1, baseline_layout.1);
            }
            assert_eq!(view.editor.document().unwrap().history_lengths(), history);
            let target = crate::properties::target(&view.editor).unwrap();
            let field = &view.authoring.property_forms.entries[&target].fields
                [&zipzi_editor_core::property::bone::X.key];
            assert!((field.parsed.as_ref().unwrap().number().unwrap() - x).abs() < 1e-3);
            let expected_baseline = match input {
                BoneInput::Keyboard
                | BoneInput::SetupKeyboard
                | BoneInput::KeepChildren
                | BoneInput::Canvas
                | BoneInput::Warp
                | BoneInput::Split
                | BoneInput::Auto
                | BoneInput::Scalar => x,
                BoneInput::Properties | BoneInput::SetupProperties => original_x,
            };
            assert!((field.baseline.number().unwrap() - expected_baseline).abs() < 1e-3);
            let displayed = properties
                .read(cx)
                .field_input(zipzi_editor_core::property::bone::X.key);
            let displayed_x = displayed.read(cx).value().parse::<f64>().unwrap();
            assert!(
                (displayed_x - x).abs() < 1e-3,
                "X control did not follow the candidate"
            );
            last_x = x;
            last_origin = visible_x;
        });
    }
    cx.run_until_parked();

    if timed {
        assert_eq!((dispatch.len(), draws.len()), (120, 120));
        dispatch.sort_unstable();
        draws.sort_unstable();
        eprintln!(
            "{input:?} (120 moves, ns) dispatch p50={} p95={}, through headless draw p50={} p95={}",
            dispatch[59], dispatch[113], draws[59], draws[113]
        );
    }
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
    h.in_window(cx, |window, cx| {
        if matches!(input, BoneInput::Scalar) {
            // Diagonal motion adds an ordinary Y sample alongside the X curve.
            // Coming back to horizontal removes just that provisional shape.
            slide(window, position(8) + point(px(0.), px(12.)), false, cx);
            let model = h.document(cx).skeletal_document();
            assert!(
                model
                    .bindings_for_scene(&model.bone_order()[0])
                    .next()
                    .is_some()
            );
            slide(window, position(8), false, cx);
        }
        if keyboard {
            window.dispatch_event(key_up(), cx);
        } else {
            release(window, position(8), cx);
        }
    });
    cx.run_until_parked();
    h.view.update(cx, |view, cx| {
        assert_eq!(
            view.editor.document().unwrap().history_lengths().0,
            history.0 + 1
        );
        assert_eq!(candidate_x(view), last_x);
        if let Some((local, _)) = child {
            assert!(!view.editor.canvas_keeps_bone_children());
            assert!((child_local(view) + last_x - local - original_x).abs() < 1e-4);
        }
        if matches!(input, BoneInput::Auto | BoneInput::Scalar) {
            let model = view.editor.document().unwrap().skeletal_document();
            let id = &model.bone_order()[0];
            assert_eq!(
                model.bindings_for_scene(id).next().is_some(),
                matches!(input, BoneInput::Auto)
            );
            assert_eq!(model.bone(id).unwrap().setup.x, original_x);
        }
        view.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(candidate_x(view), original_x);
        if let Some((local, _)) = child {
            assert_eq!(child_local(view), local);
            assert!(!view.editor.canvas_keeps_bone_children());
        }
        if let Some(y) = original_y {
            assert_eq!(candidate_y(view), y);
        }
        assert_eq!(
            view.editor.document().unwrap().history_lengths().0,
            history.0
        );
        view.redraw(cx);
    });
    h.in_window(cx, |window, cx| {
        h.view
            .update(cx, |view, cx| deliver_modeling(view, Some(window), cx));
        window.render_frame(cx);
    });
    let before_cancel = h.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().history_lengths()
    });
    start(cx);
    assert_ne!(
        h.view.read_with(cx, |view, _| candidate_x(view)),
        original_x
    );
    h.in_window(cx, |window, cx| {
        window.press("escape", cx);
        if keyboard {
            window.dispatch_event(key_up(), cx);
        } else {
            release(window, position(2), cx);
        }
    });
    cx.run_until_parked();
    h.in_window(cx, |window, cx| {
        window.render_frame(cx);
        let view = h.view.read(cx);
        assert_eq!(candidate_x(view), original_x);
        if let Some((local, _)) = child {
            assert_eq!(child_local(view), local);
            assert!(!view.editor.canvas_keeps_bone_children());
        }
        assert_eq!(
            view.editor.document().unwrap().history_lengths(),
            before_cancel
        );
        assert!(!view.editor.document().unwrap().has_pending_edit());
        let field = properties
            .read(cx)
            .field_input(zipzi_editor_core::property::bone::X.key);
        assert!((field.read(cx).value().parse::<f64>().unwrap() - original_x).abs() < 1e-3);
    });
    if keyboard {
        h.in_window(cx, |window, cx| {
            h.view.update(cx, |view, cx| {
                view.request_preview_for_input(0);
                deliver_modeling(view, Some(window), cx);
            });
            window.dispatch_event(arrow(false), cx);
            assert!(h.editor(cx).current_viewport_interaction().is_some());
            let focus = h.view.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.dispatch_event(key_up(), cx);
        });
        cx.run_until_parked();
        h.view.read_with(cx, |view, _| {
            assert_eq!(candidate_x(view), original_x);
            assert!(view.editor.current_viewport_interaction().is_none());
            assert_eq!(
                view.editor.document().unwrap().history_lengths(),
                before_cancel
            );
        });
    }
    if matches!(input, BoneInput::Auto | BoneInput::Scalar) {
        h.in_window(cx, |window, cx| {
            let doc = h.document(cx);
            let model = doc.skeletal_document();
            let object = ObjectRef::new(ObjectKind::Bone, &model.bone_order()[0]);
            assert!(
                doc.ordinary_binding(&object).is_none(),
                "Cancelled binding remained in the object index"
            );
            window.press("k", cx);
            window.render_frame(cx);
            window.press("k", cx);
            let doc = h.document(cx);
            assert_eq!(
                doc.history_lengths().0,
                before_cancel.0 + 1,
                "{:?}",
                h.view.read(cx).feedback.error
            );
            let model = doc.skeletal_document();
            assert_eq!(
                model
                    .bindings_for_scene(&model.bone_order()[0])
                    .next()
                    .is_some(),
                matches!(input, BoneInput::Auto)
            );
            assert_eq!(candidate_x(h.view.read(cx)), original_x);
        });
    }
}

#[gpui_kit::test]
fn parameter_canvas_bone_rotate_after_key_with_another_axis_driving_rotation(
    cx: &mut TestAppContext,
) {
    use super::super::{canvas::common::present_canvas, setup_function_document};
    use zipzi_core::{function::PropertyKey, skeleton::BoneChannel};
    use zipzi_editor_core::{Document, EditorCommand, ObjectKind, ObjectRef, TimelineChannelId};

    let assets = tempfile::tempdir().unwrap();
    let path = assets.path().join("blink.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let model = doc.skeletal_document();
    let bone = ObjectRef::new(ObjectKind::Bone, &model.bone_order()[0]);
    let h = setup_function_document(cx, doc, assets);
    h.view.update(cx, |v, cx| {
        let id = v.editor.active_id().unwrap();
        v.editor
            .open_character_axis(id, &model.parameter_order()[1])
            .unwrap();
        let source = v
            .editor
            .document()
            .unwrap()
            .parameter_timeline()
            .unwrap()
            .source();
        v.editor
            .add_parameter_property(
                id,
                source,
                &TimelineChannelId::Property(PropertyKey::Bone {
                    bone: bone.id.clone(),
                    channel: BoneChannel::Rotation,
                }),
            )
            .unwrap();
        v.editor
            .open_character_axis(id, &model.parameter_order()[0])
            .unwrap();
        v.editor.inspect_authoring_object(id, bone.clone()).unwrap();
        v.redraw(cx);
    });
    present_canvas(&h, cx);
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths().0);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(zipzi_editor_core::PanelKind::FunctionEditor, w, cx)
        });
        w.render_frame(cx);
        w.click("function-add", cx);
        w.render_frame(cx);
        assert_ne!(w.find("grid-cell-key").disabled(), Some(true));
        w.click("grid-cell-key", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths().0, history + 1);
        assert!(
            h.document(cx)
                .skeletal_document()
                .bindings_for_scene(&bone.id)
                .next()
                .is_some()
        );
        assert!(w.try_find("grid-cell-key").is_none());
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths().0, history);
        w.press("k", cx);
        w.render_frame(cx);
        w.press("k", cx);
        assert_eq!(h.document(cx).history_lengths().0, history + 1);
    });
    present_canvas(&h, cx);
    // The fixture's root joint lies outside the initial viewport.
    h.in_window(cx, |w, cx| {
        let size = w.find("canvas-body").bounds().size;
        h.view.update(cx, |v, cx| {
            let p = v.editor.overlay().bone_ring.unwrap().origin;
            v.editor
                .pan_viewport(
                    v.editor.primary_viewport_binding().unwrap(),
                    zipzi_editor_core::ViewportPoint {
                        x: f32::from(size.width) * 0.5 - p.x,
                        y: f32::from(size.height) * 0.5 - p.y,
                    },
                )
                .unwrap();
            v.redraw(cx);
        });
    });
    present_canvas(&h, cx);
    let center = h.in_window(cx, |w, cx| {
        let overlay = h.editor(cx).overlay();
        assert!(overlay.feedback.bone_handle_restrictions.rotate.is_none());
        let p = overlay.bone_ring.unwrap().origin;
        w.find("canvas-body").bounds().origin + point(px(p.x), px(p.y))
    });
    let start = center + point(px(22.), px(0.));
    let end = center + point(px(0.), px(-22.));
    let rotation = |view: &crate::EditorView| {
        let model = view.editor.document().unwrap().skeletal_document();
        zipzi_core::evaluation::sample_bone_base(&model, |_| None).unwrap()[0].rotation
    };
    for cancel in [true, false] {
        h.in_window(cx, |w, cx| press(w, start, cx));
        for (point, angle) in [(center + point(px(15.), px(-15.)), 45.), (end, 90.)] {
            let count = std::rc::Rc::new(std::cell::Cell::new(0));
            let seen = count.clone();
            let observer =
                cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
            h.in_window(cx, |w, cx| slide(w, point, false, cx));
            cx.run_until_parked();
            drop(observer);
            if point == end {
                assert_eq!(count.get(), 0, "continuous rotation notified EditorView");
            }
            present_canvas(&h, cx);
            h.view.read_with(cx, |v, _| {
                assert!(
                    (rotation(v) - angle).abs() < 0.01,
                    "expected {angle}, got {} at {point:?}, {:?}",
                    rotation(v),
                    v.feedback.error
                );
                let fields = v.editor.canvas_pose_properties(&bone).unwrap().unwrap();
                let displayed = fields[&zipzi_editor_core::property::bone::ROTATION.key]
                    .number()
                    .unwrap();
                assert!((displayed - f64::from(angle)).abs() < 0.01);
                let [x, y] = v.editor.overlay().bone_ring.unwrap().direction;
                assert!((y.atan2(x).to_degrees() + angle).abs() < 0.01);
                assert_eq!(
                    v.editor.document().unwrap().history_lengths().0,
                    history + 1
                );
            });
        }
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, end, cx);
            w.render_frame(cx);
            assert_eq!(
                h.document(cx).history_lengths().0,
                history + 1 + usize::from(!cancel)
            );
        });
        if !cancel {
            h.view.update(cx, |v, cx| {
                assert!((rotation(v) - 90.).abs() < 0.01);
                v.editor.execute(EditorCommand::Undo).unwrap();
                v.redraw(cx);
            });
        }
        present_canvas(&h, cx);
        assert_eq!(h.view.read_with(cx, |v, _| rotation(v)), 0.);
    }
}

#[gpui_kit::test]
fn parameter_first_k_creates_bone_and_warp_keyforms(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditorCommand, ObjectKind, PanelKind};
    let (mut doc, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let axis = doc.create_parameter(Default::default()).unwrap();
    let create = doc
        .plan_scene_object_creation(zipzi_editor_core::SceneObjectType::Bone, "Bone".into(), &[])
        .unwrap();
    let objects = [
        doc.execute_scene_object_creation(&create)
            .unwrap()
            .suggested_selection[0]
            .clone(),
        document_fixture::object(ObjectKind::Deformer, 502),
    ];
    let h = setup_with_document(cx, doc, assets);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor.open_character_axis(id, &axis).unwrap();
            v.editor
                .execute(EditorCommand::SelectObjects(objects.to_vec()))
                .unwrap();
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        let history = h.document(cx).history_lengths().0;
        w.click("function-add", cx);
        w.render_frame(cx);
        w.find("grid-cell-key");
        w.click("function-add-close", cx);
        w.render_frame(cx);
        w.press("k", cx);
        w.render_frame(cx);
        let check = |cx: &gpui_kit::App, count: usize| {
            let doc = h.document(cx);
            assert_eq!(doc.history_lengths().0, history + count);
            for object in &objects {
                let binding = doc.ordinary_binding(object);
                if count == 0 {
                    assert!(binding.is_none());
                    continue;
                }
                let binding = binding.unwrap();
                assert_eq!(binding.axes[0].parameter_id, axis);
                assert_eq!(binding.axes[0].keys.len(), count);
            }
        };
        check(cx, 1);
        w.press("k", cx);
        w.render_frame(cx);
        check(cx, 1);
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor.locate_function_input(id, 0.5).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.press("k", cx);
        w.render_frame(cx);
        check(cx, 1);
        w.click("grid-remove-confirm", cx);
        w.render_frame(cx);
        check(cx, 2);
        for n in [1, 0] {
            h.view.update(cx, |v, cx| {
                v.editor.execute(EditorCommand::Undo).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            check(cx, n);
        }
    });
}
