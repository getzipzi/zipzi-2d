use super::super::{document_fixture, setup_function_document};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    InputEvent as _, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, TestAppContext, point, px,
};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{
    AnimationEvaluator, CommandId, PaletteProjection, SceneObjectType, ViewportInteractionKind,
};

use super::super::canvas::common::present_motion;

// These tests measure the angle from origin to tip. New bones start at length zero.
fn set_forearm_length(editor: &mut zipzi_editor_core::Editor) {
    use zipzi_editor_core::{PropertyPatch, PropertyScope, PropertyValue, property::bone::LENGTH};
    let object = zipzi_editor_core::ObjectRef::new(
        zipzi_editor_core::ObjectKind::Bone,
        &editor.document().unwrap().skeletal_document().bone_order()[0],
    );
    editor
        .commit_properties(
            editor.editing_context_token().unwrap(),
            object,
            PropertyPatch {
                scope: PropertyScope::Object,
                expected: [(LENGTH.key, PropertyValue::Float(0.))].into(),
                changes: [(LENGTH.key, PropertyValue::Float(32.))].into(),
            },
        )
        .unwrap();
}

#[gpui_kit::test]
fn object_properties_drag_writes_raw_motion_keys_in_editing_mode(cx: &mut TestAppContext) {
    use super::super::slide_number_input::{press, release, slide};
    use gpui_kit::RelativeMouseMoveEvent;
    use zipzi_core::skeleton::BoneChannel;
    use zipzi_editor_core::{AnimationPreviewEffects, EditorCommand, PanelKind, TimelineChannelId};

    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = super::super::setup_with_document(cx, document, assets);
    let bone = h.view.update(cx, |view, _| {
        let document = view.editor.active_id().unwrap();
        let plan = view
            .editor
            .plan_scene_object_creation_in(
                PaletteProjection::Organization,
                SceneObjectType::Bone,
                "Forearm".into(),
                &[],
            )
            .unwrap();
        view.editor
            .execute_scene_object_creation(document, &plan)
            .unwrap();
        set_forearm_length(&mut view.editor);
        view.editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone_order()[0]
            .clone()
    });
    let channel = TimelineChannelId::Property(StateProperty::Bone {
        bone: bone.clone(),
        channel: BoneChannel::Rotation,
    });
    let value = |view: &crate::EditorView| view.editor.motion_field_value(&channel).unwrap();
    let mut evaluator = AnimationEvaluator::default();
    let (origin, baseline, history) = h.in_window(cx, |window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.click(("animation-motion", 0usize), cx);
        let document = h.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::BoneTree, None, window, cx);
            view.redraw(cx);
            view.editor.active_id().unwrap()
        });
        window.render_frame(cx);
        window.click(format!("bone-label-{bone}"), cx);
        window.render_frame(cx);
        super::super::properties::reveal(window, "motion-key-rotation", cx);
        window.click("motion-key-rotation", cx);
        h.view.update(cx, |view, cx| {
            view.editor.seek_timeline(document, 0.5).unwrap();
            present_motion(view, cx, &mut evaluator);
            view.redraw(cx);
        });
        window.render_frame(cx);
        super::super::properties::reveal(window, "property-input-rotation", cx);
        let origin = window
            .within("property-input-rotation")
            .find("slide-number-input")
            .bounds()
            .center();
        let view = h.view.read(cx);
        assert_eq!(
            view.editor.animation().unwrap().preview_effects(),
            AnimationPreviewEffects {
                expressions: false,
                motion_fades: false,
                physics: false
            }
        );
        assert_eq!(view.editor.motion_field_key_at_head(&channel), Some(false));
        (
            origin,
            value(view),
            view.editor.document().unwrap().history_lengths(),
        )
    });

    for commit in [false, true] {
        h.in_window(cx, |window, cx| press(window, origin, cx));
        assert!(
            h.view
                .read_with(cx, |view, _| view.editor.timeline_edit().is_none())
        );
        let mut previous = baseline;
        let mut rows = None;
        for dx in [16., 32.] {
            h.in_window(cx, |window, cx| {
                if dx == 16. {
                    slide(window, origin + point(px(dx), px(0.)), false, cx);
                } else {
                    window.dispatch_event(
                        RelativeMouseMoveEvent {
                            delta: point(px(16.), px(0.)),
                            pressed_button: Some(MouseButton::Left),
                            modifiers: Default::default(),
                        }
                        .to_platform_input(),
                        cx,
                    );
                }
            });
            cx.run_until_parked();
            previous = h.view.update(cx, |view, cx| {
                let candidate = view.editor.timeline_edit().unwrap().identity;
                assert_eq!(view.editor.document().unwrap().history_lengths(), history);
                let projection = view.editor.timeline_projection().unwrap();
                if let Some(rows) = &rows {
                    assert!(std::sync::Arc::ptr_eq(rows, &projection.rows));
                }
                rows = Some(projection.rows.clone());
                let value = value(view);
                assert!(
                    value > previous,
                    "At {dx}px rotation was {value}, after {previous}. Edit {candidate:?}, error {:?}",
                    view.feedback.error
                );
                present_motion(view, cx, &mut evaluator);
                let frame = view.animation_frame().unwrap().state.viewport;
                assert_eq!(frame.content.candidate, Some(candidate));
                let bone = &view.editor.animation_object_overlay(frame).bones[0];
                let shown = (bone.origin.y - bone.tip.y)
                    .atan2(bone.tip.x - bone.origin.x)
                    .to_degrees();
                assert!(
                    (shown - value).abs() < 0.002,
                    "Canvas rotation {shown}, field {value}"
                );
                let dock = view.dock.as_ref().unwrap();
                let field = dock
                    .properties
                    .read(cx)
                    .field_input(zipzi_editor_core::property::bone::ROTATION.key);
                let field = field.read(cx).value().parse::<f32>().unwrap();
                assert!((field - value).abs() < 0.002);
                value
            });
        }
        h.in_window(cx, |window, cx| {
            if !commit {
                window.press("escape", cx);
            }
            release(window, origin + point(px(16.), px(0.)), cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        h.view.update(cx, |view, cx| {
            assert!(view.editor.timeline_edit().is_none());
            if commit {
                assert_eq!(
                    view.editor.document().unwrap().history_lengths().0,
                    history.0 + 1
                );
                assert_eq!(view.editor.motion_field_key_at_head(&channel), Some(true));
                assert!((value(view) - previous).abs() < 1e-4);
                view.editor.execute(EditorCommand::Undo).unwrap();
                view.redraw(cx);
            } else {
                assert_eq!(view.editor.document().unwrap().history_lengths(), history);
            }
            assert!((value(view) - baseline).abs() < 1e-4);
            assert_eq!(view.editor.motion_field_key_at_head(&channel), Some(false));
        });
    }
}

#[gpui_kit::test]
fn timeline_edits_raw_values_without_baking_expression_and_undo(cx: &mut TestAppContext) {
    use super::super::slide_number_input::{press, release, slide};
    use gpui_kit::Focusable as _;
    use zipzi_editor_core::{
        AnimationPreviewMode, EditorCommand, TimelineChannelId, TimelineRowId,
    };

    let (doc, assets) = document_fixture::animation_document().unwrap();
    let parameter = doc.parameters()[0].id.clone();
    let parameter_name = doc.parameters()[0].name.clone();
    let channel = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: parameter.clone(),
    });
    let row = TimelineRowId::Channel(channel.clone());
    let (expression, entry) = doc
        .expression_resources()
        .iter()
        .find(|item| item.name == "Add")
        .map(|item| {
            (
                item.id.clone(),
                doc.expression_definition(&item.id).unwrap().entries[0]
                    .id
                    .clone(),
            )
        })
        .unwrap();
    let h = setup_function_document(cx, doc, assets);
    let mut evaluator = AnimationEvaluator::default();
    let raw_value = |view: &crate::EditorView| {
        let projection = view.editor.timeline_projection().unwrap();
        let time = f64::from(view.editor.animation().unwrap().edit_time);
        projection.raw_value(&channel, None, time).unwrap()
    };
    let (baseline, origin, timeline, history) = h.in_window(cx, |window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.click(("animation-motion", 0usize), cx);
        let baseline = h.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .select_expression(document, expression.clone())
                .unwrap();
            view.editor.seek_timeline(document, 0.5).unwrap();
            present_motion(view, cx, &mut evaluator);
            view.redraw(cx);
            raw_value(view)
        });
        window.render_frame(cx);
        assert!(window.try_find("timeline-add-expression-entry").is_none());
        assert!(
            window
                .try_find(format!("timeline-expression-value-{entry}"))
                .is_none()
        );
        assert_eq!(
            h.document(cx)
                .expression_definition(&expression)
                .unwrap()
                .entries
                .len(),
            1
        );
        let value = format!("timeline-number-RowValue({row:?})");
        let origin = window.within("timeline-rows").find(value).bounds().center();
        let timeline = h.view.read(cx).dock.as_ref().unwrap().timeline.clone();
        let shown: f32 = timeline.read(cx).row_value_text(&row, cx).parse().unwrap();
        assert_eq!(shown, baseline);
        let history = h.document(cx).history_lengths();
        (baseline, origin, timeline, history)
    });
    for commit in [false, true] {
        h.in_window(cx, |window, cx| {
            press(window, origin, cx);
        });
        let mut previous = baseline;
        for dx in [8., 16.] {
            h.in_window(cx, |window, cx| {
                slide(window, origin + point(px(dx), px(0.)), false, cx);
            });
            cx.run_until_parked();
            previous = h.in_window(cx, |window, cx| {
                let raw = h.view.update(cx, |view, cx| {
                    assert!(view.editor.timeline_edit().is_some());
                    assert_eq!(view.editor.document().unwrap().history_lengths(), history);
                    assert_eq!(
                        view.editor.animation().unwrap().preview_mode,
                        AnimationPreviewMode::Editing
                    );
                    let raw = raw_value(view);
                    present_motion(view, cx, &mut evaluator);
                    let presented = view.displayed_animation().unwrap().parameters[&parameter];
                    assert!((raw + 0.3 - presented).abs() < 1e-4);
                    raw
                });
                assert!(raw > previous);
                window.render_frame(cx);
                let field = window.within(format!("timeline-number-RowValue({row:?})"));
                let surface = field.find("slide-number-surface");
                assert_eq!(surface.bounds().center(), origin);
                assert_eq!(surface.value().unwrap().split_once('.').unwrap().1.len(), 1);
                let shown = timeline.read(cx).row_display_value(&row, cx);
                assert!(
                    (shown - f64::from(raw)).abs() < 1e-4,
                    "row {shown}, motion {raw}"
                );
                raw
            });
        }
        h.in_window(cx, |window, cx| {
            if !commit {
                window.press("escape", cx);
            }
            release(window, origin + point(px(16.), px(0.)), cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |window, cx| {
            let view = h.view.read(cx);
            assert!(view.editor.timeline_edit().is_none());
            if commit {
                assert_eq!(
                    view.editor.document().unwrap().history_lengths().0,
                    history.0 + 1
                );
                assert!((raw_value(view) - previous).abs() < 1e-4);
            } else {
                assert_eq!(view.editor.document().unwrap().history_lengths(), history);
                assert!((raw_value(view) - baseline).abs() < 1e-4);
            }
            window.render_frame(cx);
        });
    }
    h.in_window(cx, |window, cx| {
        h.view.update(cx, |view, cx| {
            view.editor.execute(EditorCommand::Undo).unwrap();
            assert!((raw_value(view) - baseline).abs() < 1e-4);
            view.redraw(cx);
        });
        window.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.editor
                .open_expression(v.editor.active_id().unwrap(), &expression)
                .unwrap();
            v.redraw(cx);
        });
        window.render_frame(cx);
        assert!(window.try_find("timeline-graph").is_none());
        assert_eq!(
            timeline.read(cx).expression_row_name(&entry),
            parameter_name
        );
        window.click(format!("expression-name-{entry}"), cx);
        window.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.animation().unwrap().edit_time, 0.5);
        assert_eq!(
            editor.active_inspection().unwrap().object().unwrap().id,
            entry
        );
        window.click(format!("timeline-expression-value-{entry}"), cx);
        window.render_frame(cx);
        let input = timeline.read(cx).expression_input(&entry);
        assert!(input.read(cx).focus_handle(cx).is_focused(window));
        input.update(cx, |input, cx| {
            input.replace_all("0.45", window, cx);
        });
        window.press("enter", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |window, cx| {
        let value = h.document(cx).expression_entry(&entry).unwrap().1.value;
        assert_eq!(value, 0.45, "{:?}", h.view.read(cx).feedback.error);
        window.click("timeline-add-expression-entry", cx);
        window.render_frame(cx);
        assert!(window.find("expression-add-dialog").visible());
        assert_eq!(
            h.document(cx)
                .expression_definition(&expression)
                .unwrap()
                .entries
                .len(),
            1
        );
        window.press("enter", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |_, cx| {
        let editor = &h.view.read(cx).editor;
        assert_eq!(
            editor
                .document()
                .unwrap()
                .expression_definition(&expression)
                .unwrap()
                .entries
                .len(),
            2
        );
    });
}

#[gpui_kit::test]
fn function_editor_expression_drag(cx: &mut TestAppContext) {
    use super::super::slide_number_input::{press, release, slide};
    use std::{cell::Cell, rc::Rc, sync::Arc};
    use zipzi_editor_core::EditorCommand;

    let (doc, assets) = document_fixture::animation_document().unwrap();
    let parameter = doc.parameters()[0].id.clone();
    let expression = doc
        .expression_resources()
        .iter()
        .find(|resource| resource.name == "Add")
        .unwrap()
        .id
        .clone();
    let entry = doc.expression_definition(&expression).unwrap().entries[0]
        .id
        .clone();
    let h = super::super::setup_function_document(cx, doc, assets);
    let mut evaluator = AnimationEvaluator::default();
    let (origin, control) = h.in_window(cx, |window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.click(("animation-motion", 0usize), cx);
        h.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .select_expression(document, expression.clone())
                .unwrap();
            view.editor.open_expression(document, &expression).unwrap();
            present_motion(view, cx, &mut evaluator);
            view.redraw(cx);
        });
        window.render_frame(cx);
        let origin = window
            .find(format!("timeline-expression-value-{entry}"))
            .bounds()
            .center();
        let view = h.view.read(cx);
        let control = view
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .expression_number(&entry);
        (origin, control)
    });
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    let _observer =
        cx.update(|cx| cx.observe(&h.view, move |_, _| observed.set(observed.get() + 1)));
    for outcome in ["escape", "deactivate", "release", "switch"] {
        let (projection, history) = h.view.read_with(cx, |view, _| {
            (
                view.editor.timeline_projection().unwrap(),
                view.editor.document().unwrap().history_lengths(),
            )
        });
        h.in_window(cx, |window, cx| {
            window.activate_window();
            press(window, origin, cx);
        });
        assert!(!h.view.read_with(cx, |view, _| {
            view.editor.document().unwrap().has_pending_edit()
        }));
        let before_notifications = notifications.get();
        for (delta, value) in [(8., 0.31_f32), (16., 0.32)] {
            h.in_window(cx, |window, cx| {
                slide(window, origin + point(px(delta), px(0.)), false, cx)
            });
            cx.run_until_parked();
            h.in_window(cx, |window, cx| {
                h.view.update(cx, |view, cx| {
                    let doc = view.editor.document().unwrap();
                    assert!(doc.has_pending_edit());
                    assert_eq!(doc.history_lengths(), history);
                    assert!((doc.expression_entry(&entry).unwrap().1.value - value).abs() < 1e-5);
                    assert!(Arc::ptr_eq(
                        &projection,
                        &view.editor.timeline_projection().unwrap()
                    ));
                    present_motion(view, cx, &mut evaluator);
                    let presented = view.displayed_animation().unwrap().parameters[&parameter];
                    assert!((presented - value).abs() < 1e-5);
                });
                window.render_frame(cx);
                let field = window.within(format!("timeline-expression-value-{entry}"));
                let surface = field.find("slide-number-surface");
                assert_eq!(surface.bounds().center(), origin);
                assert_eq!(surface.value(), Some("0.3"));
                assert!((control.read(cx).benchmark_value() - f64::from(value)).abs() < 1e-5);
            });
        }
        assert_eq!(notifications.get(), before_notifications);
        if outcome == "deactivate" {
            gpui_kit::VisualTestContext::from_window(h.window, cx).deactivate_window();
        }
        h.in_window(cx, |window, cx| {
            match outcome {
                "escape" => window.press("escape", cx),
                "switch" => h.view.update(cx, |view, cx| {
                    let document = view.editor.active_id().unwrap();
                    view.editor.enter_setup(document).unwrap();
                    view.redraw(cx);
                }),
                _ => {}
            }
            window.render_frame(cx);
            release(window, origin + point(px(16.), px(0.)), cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |window, cx| {
            h.view.update(cx, |view, cx| {
                let doc = view.editor.document().unwrap();
                assert!(!doc.has_pending_edit());
                let value = doc.expression_entry(&entry).unwrap().1.value;
                if outcome == "release" {
                    assert_eq!(doc.history_lengths().0, history.0 + 1);
                    assert!((value - 0.32).abs() < 1e-5);
                    view.editor.execute(EditorCommand::Undo).unwrap();
                    assert_eq!(
                        view.editor
                            .document()
                            .unwrap()
                            .expression_entry(&entry)
                            .unwrap()
                            .1
                            .value,
                        0.3
                    );
                    view.redraw(cx);
                } else {
                    assert_eq!(doc.history_lengths().0, history.0);
                    assert_eq!(value, 0.3);
                }
            });
            window.render_frame(cx);
        });
    }
}

#[gpui_kit::test]
fn timeline_composed_curve_uses_viewport_values(cx: &mut TestAppContext) {
    use zipzi_editor_core::{TimelineChannelId, TimelineDisplayMode, TimelineRowId};
    cx.update(|cx| cx.set_reduce_motion(true));
    let (doc, assets) = document_fixture::animation_document().unwrap();
    let channel = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: doc.parameters()[0].id.clone(),
    });
    let expression = doc
        .expression_resources()
        .iter()
        .find(|item| item.name == "Add")
        .unwrap()
        .id
        .clone();
    let h = setup_function_document(cx, doc, assets);
    h.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.click(("animation-motion", 0usize), cx);
        h.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor.select_expression(document, expression).unwrap();
            view.editor
                .set_animation_preview_mode(
                    document,
                    zipzi_editor_core::AnimationPreviewMode::Result,
                )
                .unwrap();
            view.editor
                .update_timeline_view(document, |state| {
                    state.mode = TimelineDisplayMode::Curves;
                    state
                        .channels
                        .insert(TimelineRowId::Channel(channel.clone()));
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |view, cx| {
        let timeline = view.dock.as_ref().unwrap().timeline.read(cx);
        let projection = view.editor.timeline_projection().unwrap();
        let &(time, value) = timeline
            .composed_points(&channel)
            .unwrap()
            .iter()
            .min_by(|a, b| (a.0 - 0.5).abs().total_cmp(&(b.0 - 0.5).abs()))
            .unwrap();
        let raw = projection
            .raw_value(&channel, None, f64::from(time))
            .unwrap();
        assert!((value - (raw + 0.3)).abs() < 1e-4);
    });
    h.in_window(cx, |window, cx| {
        super::super::animation::toggle_preview_effect(window, "animation-preview-expressions", cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |view, cx| {
        let state = view.editor.animation().unwrap();
        assert!(state.preview_effects().physics);
        assert!(state.preview_effects().motion_fades);
        let timeline = view.dock.as_ref().unwrap().timeline.read(cx);
        assert!(timeline.composed_points(&channel).is_none());
    });
}

#[gpui_kit::test]
fn animation_select_deformer_displays_its_readonly_properties(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ModelPoint, ObjectKind, PropertyValue, property::deformer};

    let (document, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let h = setup_function_document(cx, document, assets);
    h.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        assert!(window.try_find("canvas-toolbar").is_some());
        assert!(window.try_find("animation-tool-options").is_none());
        let (identity, transform, _) = h.view.update(cx, |view, cx| {
            let binding = view.editor.primary_viewport_binding().unwrap();
            view.editor.reset_viewport(binding).unwrap();
            present_motion(view, cx, &mut AnimationEvaluator::default())
        });
        window.render_frame(cx);
        for button in ["btn_warp_deformers", "btn_bones"] {
            assert_eq!(window.find(button).checked(), Some(true));
            window.click(button, cx);
            window.render_frame(cx);
            assert_eq!(window.find(button).checked(), Some(false));
            if button == "btn_warp_deformers" {
                assert!(
                    h.editor(cx)
                        .animation_object_overlay(identity)
                        .deformers
                        .is_empty()
                );
            } else {
                assert!(
                    h.editor(cx)
                        .animation_object_overlay(identity)
                        .bones
                        .is_empty()
                );
            }
            window.click(button, cx);
            window.render_frame(cx);
            if button == "btn_warp_deformers" {
                assert!(
                    !h.editor(cx)
                        .animation_object_overlay(identity)
                        .deformers
                        .is_empty()
                );
            }
        }
        let history = h.document(cx).history_lengths();
        {
            let position = ModelPoint { x: 0., y: 128. };
            let id = 502;
            let shown = deformer::ROWS;
            let hidden = zipzi_editor_core::property::bone::ROTATION;
            let point_in_view = transform.to_viewport(position);
            let cursor = window.find("canvas-body").bounds().origin
                + point(px(point_in_view.x), px(point_in_view.y));
            window.dispatch_event(
                MouseMoveEvent {
                    position: cursor,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let overlay = h.editor(cx).animation_object_overlay(identity);
            assert!(overlay.deformers.iter().any(|d| d.hovered));
            assert!(overlay.feedback.hovered_object_label.is_some());
            window.click_at(
                "canvas-body",
                point(px(point_in_view.x), px(point_in_view.y)),
                cx,
            );
            window.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            let target = crate::properties::target(editor).unwrap();
            assert_eq!(
                target.object,
                document_fixture::object(ObjectKind::Deformer, id)
            );
            assert_eq!(
                target.values(editor).unwrap()[&deformer::ROWS.key],
                PropertyValue::Integer(i64::from(
                    h.document(cx)
                        .skeletal_document()
                        .transform(&target.object.id)
                        .unwrap()
                        .warp
                        .rows
                ))
            );
            let form = target.definition(editor);
            assert!(form.field(shown.key).unwrap().binding.readonly);
            assert!(form.field(hidden.key).is_none());
        }
        let p = transform.to_viewport(ModelPoint { x: 0., y: 128. });
        let press = window.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
        let end = press + point(px(18.), px(12.));
        use super::super::slide_number_input::{press_with_modifiers, release, slide};
        press_with_modifiers(
            window,
            press,
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        slide(window, end, true, cx);
        release(window, end, cx);
        let editor = &h.view.read(cx).editor;
        // A small Shift marquee does not enclose the Warp. Keep the current selection.
        let parent = document_fixture::object(ObjectKind::Deformer, 501);
        let warp = document_fixture::object(ObjectKind::Deformer, 502);
        assert_eq!(editor.workspace_selection(), std::slice::from_ref(&warp));
        assert!(editor.current_viewport_interaction().is_none());
        window.press("secondary-a", cx);
        window.render_frame(cx);
        let selected = h.editor(cx).workspace_selection();
        assert_eq!(selected.len(), 2);
        assert!(selected.contains(&parent) && selected.contains(&warp));
        window.press("escape", cx);
        window.render_frame(cx);
        window.click("btn_warp_deformers", cx);
        window.render_frame(cx);
        window.click("tool_lasso", cx);
        window.press("secondary-a", cx);
        window.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.workspace_selection(), &[]);
        assert!(editor.canvas_components().is_empty());
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        crate::workspace::choose_layout(window, "layout-modeling", cx);
        window.render_frame(cx);
        assert_eq!(window.find("btn_warp_deformers").checked(), Some(true));
    });
}

#[gpui_kit::test]
fn function_editor_bone_handles(cx: &mut TestAppContext) {
    check_motion_pose(cx, false);
}

#[gpui_kit::test]
fn bone_transform_keyboard_motion_preview_and_group_keys(cx: &mut TestAppContext) {
    check_motion_pose(cx, true);
}

fn check_motion_pose(cx: &mut TestAppContext, keyboard: bool) {
    let arrow = |is_held| {
        KeyDownEvent {
            keystroke: Keystroke::parse("up").unwrap(),
            is_held,
            prefer_character_input: false,
        }
        .to_platform_input()
    };
    let arrow_up = || {
        gpui_kit::KeyUpEvent {
            keystroke: Keystroke::parse("up").unwrap(),
        }
        .to_platform_input()
    };
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = super::super::setup_function_document(cx, document, assets);
    if keyboard {
        cx.update(super::super::shortcuts::bind_bone_transforms);
    }
    h.view.update(cx, |view, _| {
        let document = view.editor.active_id().unwrap();
        view.editor.enter_setup(document).unwrap();
        let plan = view
            .editor
            .plan_scene_object_creation_in(
                PaletteProjection::Organization,
                SceneObjectType::Bone,
                "Forearm".into(),
                &[],
            )
            .unwrap();
        view.editor
            .execute_scene_object_creation(document, &plan)
            .unwrap();
        set_forearm_length(&mut view.editor);
    });
    let mut evaluator = AnimationEvaluator::default();
    let mut present = |view: &mut crate::EditorView, cx: &mut gpui_kit::Context<_>| {
        let (viewport, _, _) = present_motion(view, cx, &mut evaluator);
        view.editor.animation_object_overlay(viewport).bones[0].clone()
    };
    let press = |position| {
        MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input()
    };
    let move_to = |position| {
        MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Default::default(),
        }
        .to_platform_input()
    };
    let release = |position| {
        MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
        }
        .to_platform_input()
    };
    let (origin, shaft, row, history) = h.in_window(cx, |window, cx| {
        h.view.update(cx, |view, cx| {
            view.run_command(CommandId::ApplySpineLayout, window, cx)
        });
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        let mode = |cx: &gpui_kit::App| h.editor(cx).animation().unwrap().preview_mode;
        assert_eq!(mode(cx), zipzi_editor_core::AnimationPreviewMode::Editing);
        window.render_frame(cx);
        assert!(window.try_find("canvas-toolbar").is_some());

        let bone = h.view.update(cx, &mut present);
        window.render_frame(cx);
        let canvas = window.find("canvas-body").bounds().origin;
        let origin = canvas + point(px(bone.origin.x), px(bone.origin.y));
        let shaft = origin + point(px((bone.tip.x - bone.origin.x) * 0.6), px(0.));
        // A joint click only selects. The rotation ring offers a fixed-size grip at any zoom.
        window.dispatch_event(
            MouseMoveEvent {
                position: shaft,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        let view = h.view.read(cx);
        let overlay = view
            .editor
            .animation_object_overlay(view.animation_frame().unwrap().state.viewport);
        assert!(overlay.bones[0].hovered);
        assert_eq!(
            overlay.feedback.hovered_object_label.as_deref(),
            Some("Forearm")
        );
        let before = view.editor.document().unwrap().history_lengths();
        window.dispatch_event(press(origin), cx);
        window.dispatch_event(release(origin), cx);
        assert_eq!(mode(cx), zipzi_editor_core::AnimationPreviewMode::Editing);
        assert_eq!(h.document(cx).history_lengths(), before);
        window.render_frame(cx);
        super::super::properties::reveal(window, "property-input-rotation", cx);
        let from = origin + point(px(24.), px(0.));
        if keyboard {
            window.press("c", cx);
            assert_eq!(h.document(cx).history_lengths(), before);
            window.dispatch_event(arrow(false), cx);
        } else {
            window.dispatch_event(press(from), cx);
        }
        assert_eq!(
            h.editor(cx).current_viewport_interaction().unwrap().kind,
            ViewportInteractionKind::Pose
        );
        if !keyboard {
            window.dispatch_event(move_to(origin + point(px(24.), px(-12.))), cx);
        }
        assert!(
            h.editor(cx).timeline_edit().is_some(),
            "move: {:?}",
            h.view.read(cx).feedback.error
        );
        let editor = &h.view.read(cx).editor;
        assert_eq!(mode(cx), zipzi_editor_core::AnimationPreviewMode::Editing);
        let properties = crate::properties::target(editor)
            .unwrap()
            .values(editor)
            .unwrap();
        let rotation = properties[&zipzi_editor_core::property::bone::ROTATION.key]
            .number()
            .unwrap();
        assert!((rotation - if keyboard { 1. } else { 26.565 }).abs() < 0.002);
        let id = editor.document().unwrap().skeletal_document().bone_order()[0].clone();
        let row = zipzi_editor_core::TimelineRowId::Channel(
            zipzi_editor_core::TimelineChannelId::Property(StateProperty::Bone {
                bone: id,
                channel: zipzi_core::skeleton::BoneChannel::Rotation,
            }),
        );
        let history = editor.document().unwrap().history_lengths();
        (origin, shaft, row, history)
    });
    // Finish the first key insertion and its deferred Timeline row reveal before
    // observing the value-only moves. Hold worker results for manual frame delivery.
    let (worker, _results) = crate::animation::AnimationWorker::start();
    h.view.update(cx, |view, cx| {
        view.presentation.animation_worker = Some(worker);
        present(view, cx);
    });
    h.in_window(cx, |window, cx| window.render_frame(cx));
    cx.run_until_parked();
    h.in_window(cx, |window, cx| window.draw(cx).clear(cx));
    let status_renders = h
        .view
        .read_with(cx, |view, cx| view.feedback.bar.read(cx).renders());
    let mut candidate = h
        .view
        .read_with(cx, |view, _| view.editor.timeline_edit().unwrap().identity);
    let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = notifications.clone();
    let _observer =
        cx.update(|cx| cx.observe(&h.view, move |_, _| observed.set(observed.get() + 1)));
    for (i, (dx, dy)) in [(24_f32, -24_f32), (12., -24.), (8., -24.)]
        .into_iter()
        .enumerate()
    {
        h.in_window(cx, |window, cx| {
            window.dispatch_event(
                if keyboard {
                    arrow(true)
                } else {
                    move_to(origin + point(px(dx), px(dy)))
                },
                cx,
            );
            h.view.update(cx, &mut present);
        });
        h.in_window(cx, |window, cx| window.draw(cx).clear(cx));
        h.view.read_with(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let expected = if keyboard {
                2. + i as f32
            } else {
                (-dy).atan2(dx).to_degrees()
            };
            let next = view.editor.timeline_edit().unwrap().identity;
            assert_eq!(next.edit, candidate.edit);
            assert!(next.revision > candidate.revision);
            candidate = next;
            let frame = view.animation_frame().unwrap().state.viewport;
            assert_eq!(frame.content.candidate, Some(next));
            let bone = &view.editor.animation_object_overlay(frame).bones[0];
            let angle = (bone.origin.y - bone.tip.y)
                .atan2(bone.tip.x - bone.origin.x)
                .to_degrees();
            assert!((angle - expected).abs() < 0.002);
            let timeline: f32 = dock
                .timeline
                .read(cx)
                .row_value_text(&row, cx)
                .parse()
                .unwrap();
            let properties: f32 = dock
                .properties
                .read(cx)
                .field_input(zipzi_editor_core::property::bone::ROTATION.key)
                .read(cx)
                .value()
                .parse()
                .unwrap();
            assert!(
                (timeline - expected).abs() < 0.002,
                "Timeline rotation {timeline}, expected {expected}"
            );
            assert!(
                (properties - expected).abs() < 0.002,
                "Properties rotation {properties}, expected {expected}"
            );
            assert_eq!(view.feedback.bar.read(cx).renders(), status_renders);
            assert_eq!(view.editor.document().unwrap().history_lengths(), history);
        });
    }
    if keyboard {
        assert_eq!(notifications.get(), 0);
    }
    h.in_window(cx, |window, cx| {
        window.dispatch_event(
            if keyboard {
                arrow_up()
            } else {
                release(origin + point(px(0.), px(-24.)))
            },
            cx,
        );
        assert!(h.editor(cx).timeline_edit().is_none());
        assert_eq!(h.document(cx).history_lengths().0, history.0 + 1);
        let history = h.document(cx).history_lengths();
        let updated = h.view.update(cx, &mut present);
        if !keyboard {
            assert!((updated.tip.x - updated.origin.x).abs() < 0.001);
        }
        assert!(updated.tip.y < updated.origin.y);
        window.render_frame(cx);

        if keyboard {
            window.dispatch_event(arrow(false), cx);
        } else {
            window.dispatch_event(press(origin + point(px(0.), px(-24.))), cx);
            window.dispatch_event(move_to(shaft), cx);
        }
        assert!(
            h.editor(cx).timeline_edit().is_some(),
            "move: {:?}",
            h.view.read(cx).feedback.error
        );
        window.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("escape").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(if keyboard { arrow_up() } else { release(shaft) }, cx);
        let editor = &h.view.read(cx).editor;
        assert!(editor.timeline_edit().is_none());
        assert!(editor.current_viewport_interaction().is_none());
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        h.view.update(cx, |v, cx| {
            v.editor
                .execute(zipzi_editor_core::EditorCommand::Undo)
                .unwrap();
            assert_eq!(
                v.editor.document().unwrap().history_lengths().0 + 1,
                history.0
            );
            assert!(
                !v.editor
                    .timeline_projection()
                    .unwrap()
                    .rows
                    .iter()
                    .any(|r| r.id == row)
            );
            v.redraw(cx);
        });
        window.render_frame(cx);
        if keyboard {
            use zipzi_core::skeleton::BoneChannel::{self, *};
            let id = h.document(cx).skeletal_document().bone_order()[0].clone();
            let mut keyed = vec![];
            for (letter, group) in [
                ("x", vec![ScaleX, ScaleY]),
                ("t", vec![X, Y]),
                ("z", vec![ShearX, ShearY]),
                ("c", vec![Rotation]),
            ] {
                h.view.update(cx, &mut present);
                let before = h.document(cx).history_lengths().0;
                window.press(letter, cx);
                window.press("shift-k", cx);
                keyed.extend(group);
                for channel in BoneChannel::ALL {
                    let field =
                        zipzi_editor_core::TimelineChannelId::Property(StateProperty::Bone {
                            bone: id.clone(),
                            channel,
                        });
                    assert_eq!(
                        h.editor(cx).motion_field_key_at_head(&field) == Some(true),
                        keyed.contains(&channel),
                        "{letter}: {channel:?}, {:?}",
                        h.view.read(cx).feedback.error
                    );
                }
                h.view.update(cx, &mut present);
                window.press("shift-k", cx);
                assert_eq!(h.document(cx).history_lengths().0, before + 1);
            }
            window.render_frame(cx);
            window.press("escape", cx);
            let editor = h.editor(cx);
            assert!(
                editor
                    .bone_transform(editor.primary_viewport_binding().unwrap())
                    .is_none()
            );
            assert_eq!(editor.workspace_selection().last().unwrap().id, id);
            let binding = editor.primary_viewport_binding().unwrap();
            window.press("z", cx);
            assert!(h.editor(cx).bone_transform(binding).is_some());
            window.press("v", cx);
            assert!(h.editor(cx).bone_transform(binding).is_none());
            assert_eq!(h.editor(cx).workspace_selection().last().unwrap().id, id);
            return;
        }
        window.press("k", cx);
        let view = h.view.read(cx);
        let bone = view
            .editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone_order()[0]
            .clone();
        for channel in zipzi_core::skeleton::BoneChannel::ALL {
            let field = zipzi_editor_core::TimelineChannelId::Property(StateProperty::Bone {
                bone: bone.clone(),
                channel,
            });
            assert_eq!(
                view.editor.motion_field_key_at_head(&field),
                channel.appearance().is_none().then_some(true),
                "{:?}",
                view.feedback.error
            );
        }
        assert_eq!(
            view.editor.document().unwrap().history_lengths().0,
            history.0
        );
        h.view.update(cx, |v, _| {
            v.editor
                .execute(zipzi_editor_core::EditorCommand::Undo)
                .unwrap();
            for channel in zipzi_core::skeleton::BoneChannel::ALL {
                let field = zipzi_editor_core::TimelineChannelId::Property(StateProperty::Bone {
                    bone: bone.clone(),
                    channel,
                });
                assert_eq!(
                    v.editor.motion_field_key_at_head(&field),
                    None,
                    "{channel:?}"
                );
            }
        });
    });
}

#[gpui_kit::test]
fn animation_tree_diamonds_timeline_keys_and_summary_share_stable_targets(cx: &mut TestAppContext) {
    use super::super::slide_number_input::{press, release, slide};
    use zipzi_core::skeleton::BoneChannel;
    use zipzi_editor_core::{
        EditorCommand, ObjectKind, ObjectRef, PanelKind, TimelineChannelId, TimelineRowId,
    };
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = super::super::setup_with_document(cx, document, assets);
    let bone = h.view.update(cx, |v, _| {
        let id = v.editor.active_id().unwrap();
        let plan = v
            .editor
            .plan_scene_object_creation_in(
                PaletteProjection::Organization,
                SceneObjectType::Bone,
                "Forearm".into(),
                &[],
            )
            .unwrap();
        v.editor.execute_scene_object_creation(id, &plan).unwrap();
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone_order()[0]
            .clone()
    });
    let channel = TimelineChannelId::Property(StateProperty::Bone {
        bone: bone.clone(),
        channel: BoneChannel::Rotation,
    });
    let row = TimelineRowId::Channel(channel.clone());
    let bone_label = format!("bone-label-{bone}");
    let doc = h.in_window(cx, |w, cx| {
        h.view.update(cx, |view, cx| {
            view.run_command(CommandId::ApplySpineLayout, w, cx)
        });
        crate::workspace::choose_layout(w, "layout-default", cx);
        let doc = h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor.create_timeline_motion(doc).unwrap();
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::BoneTree, None, w, cx);
            v.redraw(cx);
            doc
        });
        w.render_frame(cx);
        w.click(bone_label.clone(), cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.workspace_selection()[0].kind, ObjectKind::Bone);
        assert!(editor.timeline_projection().unwrap().rows.is_empty());
        // Hide the Timeline before the first key. The model stays addressable by object and field.
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .toggle(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        let length = w.find("property-input-length").bounds();
        super::super::properties::reveal(w, "motion-key-rotation", cx);
        let rotation = w.find("property-input-rotation").bounds();
        assert_eq!(rotation.left(), length.left());
        assert_eq!(rotation.right(), length.right());
        assert!(w.find("motion-key-rotation").bounds().right() <= rotation.left());
        w.click("motion-key-rotation", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).motion_field_key_at_head(&channel), Some(true));
        w.click("motion-key-rotation", cx);
        w.render_frame(cx);
        assert!(h.editor(cx).timeline_projection().unwrap().rows.is_empty());
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert_eq!(v.editor.timeline_projection().unwrap().rows.len(), 2);
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::FunctionEditor, None, w, cx);
            v.editor.seek_timeline(doc, 0.4).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        doc
    });
    cx.run_until_parked();
    super::super::properties::show(&h, "motion-key-rotation", cx);
    h.in_window(cx, |w, cx| {
        w.click("motion-key-rotation", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |_w, cx| {
        let v = h.view.read(cx);
        let p = v.editor.timeline_projection().unwrap();
        assert_eq!(
            p.tracks[&p.channel(&channel).unwrap().tracks[0]].keys.len(),
            2,
            "{:?}",
            v.feedback.error
        );
    });
    super::super::properties::show(&h, "motion-key-x", cx);
    h.in_window(cx, |w, cx| {
        w.click("motion-key-x", cx);
        w.render_frame(cx);
        let timeline = h.view.read(cx).dock.as_ref().unwrap().timeline.clone();
        let key = {
            let p = h.editor(cx).timeline_projection().unwrap();
            let id = &p.channel(&channel).unwrap().tracks[0];
            p.tracks[id].keys[1].reference.clone()
        };
        h.view.update(cx, |v, cx| {
            v.editor.seek_timeline(doc, 0.).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click(format!("timeline-label-{row:?}"), cx);
        assert_eq!(h.editor(cx).animation().unwrap().edit_time, 0.);
        assert_eq!(
            h.editor(cx)
                .animation()
                .unwrap()
                .selection
                .inspected_field
                .as_ref(),
            Some(&channel)
        );
        w.render_frame(cx);
        let pos = timeline.read(cx).key_position(&key).unwrap();
        press(w, pos, cx);
        release(w, pos, cx);
        assert!((h.editor(cx).animation().unwrap().edit_time - 0.4).abs() < 1e-5);
        assert!(h.editor(cx).timeline_view().unwrap().keys.contains(&key));
        h.view.update(cx, |v, cx| {
            v.editor.seek_timeline(doc, 0.).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let target = crate::properties::target(&h.view.read(cx).editor).unwrap();
        assert!(
            target
                .title(&h.view.read(cx).editor)
                .unwrap()
                .0
                .contains("12")
        );
        let obj = TimelineRowId::Object(channel.object().unwrap());
        let summary = point(
            pos.x,
            w.find(format!("timeline-label-{obj:?}"))
                .bounds()
                .center()
                .y,
        );
        press(w, summary, cx);
        release(w, summary, cx);
        assert_eq!(h.editor(cx).timeline_view().unwrap().keys.len(), 2);
        w.click(bone_label.clone(), cx);
        w.press("delete", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).timeline_view().unwrap().keys.len(), 2);
        let object = ObjectRef::new(ObjectKind::MotionKey, &key.key_id);
        let track = ObjectRef::new(ObjectKind::MotionTrack, &key.track_id);
        let editor = &h.view.read(cx).editor;
        let history = editor.document().unwrap().history_lengths();
        let baseline = editor.timeline_document_view().unwrap();
        let initial = baseline.object_details_json(&object).unwrap();
        let baseline_time = initial["time"].as_f64().unwrap();
        let check_details = |editor: &zipzi_editor_core::Editor| {
            let projection = editor.timeline_projection().unwrap();
            let time = projection.key(&key).unwrap().time;
            let view = editor.timeline_document_view().unwrap();
            let details = view.object_details_json(&object).unwrap();
            assert_eq!(details["time"], serde_json::json!(time as f32));
            assert_eq!(details["value"], initial["value"]);
            assert_eq!(
                view.object_index().name(&object),
                format!("Key {}", time as f32)
            );
            assert!(view.object_details_json(&track).is_some());
            assert_eq!(baseline.object_details_json(&object).unwrap(), initial);
            (time, view)
        };
        let dest = summary + point(px(36.), px(0.));
        let mut committed_time = baseline_time;
        for commit in [false, true] {
            let mut previous = baseline_time;
            let mut retained: Option<(f64, zipzi_editor_core::DocumentView)> = None;
            press(w, summary, cx);
            assert_eq!(check_details(&h.view.read(cx).editor).0, baseline_time);
            for dx in [18., 36.] {
                slide(w, summary + point(px(dx), px(0.)), false, cx);
                w.render_frame(cx);
                let editor = &h.view.read(cx).editor;
                assert!(editor.timeline_edit().is_some());
                assert_eq!(editor.document().unwrap().history_lengths(), history);
                let (time, view) = check_details(editor);
                assert!(time > previous);
                assert!(timeline.read(cx).key_position(&key).unwrap().x > summary.x);
                if let Some((prior_time, prior_view)) = retained.take() {
                    assert_eq!(
                        prior_view.object_details_json(&object).unwrap()["time"],
                        serde_json::json!(prior_time as f32)
                    );
                }
                retained = Some((time, view));
                previous = time;
            }
            if !commit {
                w.press("escape", cx);
            }
            release(w, dest, cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert!(editor.timeline_edit().is_none());
            assert_eq!(editor.animation().unwrap().edit_time, 0.);
            if commit {
                committed_time = previous;
                assert_eq!(
                    editor.document().unwrap().history_lengths().0,
                    history.0 + 1
                );
                assert_eq!(check_details(editor).0, committed_time);
            } else {
                assert_eq!(editor.document().unwrap().history_lengths(), history);
                assert_eq!(check_details(editor).0, baseline_time);
            }
        }
        for (command, time) in [
            (EditorCommand::Undo, baseline_time),
            (EditorCommand::Redo, committed_time),
        ] {
            h.view.update(cx, |v, cx| {
                v.editor.execute(command).unwrap();
                v.redraw(cx);
            });
            assert_eq!(check_details(&h.view.read(cx).editor).0, time);
        }
    });
}

#[gpui_kit::test]
fn animation_effects_preview_is_read_only_and_exiting_restores_raw_field_edits(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{
        AnimationPreviewMode, EditorCommand, PanelKind, TimelineChannelId, TimelineRowId, property,
        timeline_time,
    };
    let (doc, assets) = document_fixture::animation_document().unwrap();
    let parameter = doc.parameters()[0].id.clone();
    let channel = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: parameter.clone(),
    });
    let h = setup_function_document(cx, doc, assets);
    let mut evaluator = AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.click(("animation-motion", 0usize), cx);
        let document = h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor
                .set_animation_preview_mode(doc, AnimationPreviewMode::Result)
                .unwrap();
            let expression = v
                .editor
                .document()
                .unwrap()
                .animation_catalog()
                .expressions
                .iter()
                .find(|expression| expression.name == "Add")
                .unwrap()
                .id
                .clone();
            v.editor.select_expression(doc, expression).unwrap();
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Parameters, None, w, cx);
            v.redraw(cx);
            doc
        });
        w.click(format!("parameter-name-{parameter}"), cx);
        let mut last = None;
        for (time, playing) in [(0.4, false), (0.8, false), (1.2, true)] {
            h.view.update(cx, |v, cx| {
                if playing {
                    v.editor.toggle_animation().unwrap();
                    v.editor.advance_animation_clock(time);
                } else {
                    v.editor.seek_timeline(document, time).unwrap();
                }
                if playing && let Some(last) = last {
                    assert_eq!(v.editor.motion_field_value(&channel), Some(last));
                }
                present_motion(v, cx, &mut evaluator);
            });
            w.render_frame(cx);
            let v = h.view.read(cx);
            let shown = v.displayed_animation().unwrap().parameters[&parameter];
            let dock = v.dock.as_ref().unwrap();
            let slider = dock
                .parameters
                .read(cx)
                .parameter_display_in_test(&parameter, cx)
                .0;
            let field = dock
                .properties
                .read(cx)
                .field_input(property::parameter::MOTION_VALUE.key);
            let field = field.read(cx);
            let value = field.value().parse::<f32>().unwrap();
            let projection = v.editor.timeline_projection().unwrap();
            let raw = projection
                .raw_value(&channel, None, f64::from(time as f32))
                .unwrap();
            assert!((shown - raw).abs() > 0.01);
            assert_eq!(slider, shown);
            assert!((value - shown).abs() < 0.001);
            assert!(field.presentation().is_disabled());
            {
                let history = v.editor.document().unwrap().history_lengths();
                assert!(v.editor.toggle_motion_key(&channel, None).is_err());
                w.click(format!("parameter-motion-key-{parameter}"), cx);
                assert_eq!(h.document(cx).history_lengths(), history);
            }
            assert!(last.is_none_or(|last| (last - shown).abs() > 0.01));
            last = Some(shown);
        }

        w.click("animation-play-pause", cx);
        w.render_frame(cx);
        assert!(!h.editor(cx).animation().unwrap().playing);
        let shown = last.unwrap();
        h.view.update(cx, |v, cx| {
            v.editor
                .set_animation_preview_mode(document, AnimationPreviewMode::Editing)
                .unwrap();
            assert_eq!(v.editor.animation().unwrap().edit_time, 0.);
            v.editor.seek_timeline(document, 1.2).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let row = TimelineRowId::Channel(channel.clone());
        for (seek, button) in [
            (None, "motion-key-motion_value".to_owned()),
            (Some(0.7), format!("parameter-motion-key-{parameter}")),
            (Some(0.9), format!("timeline-insert-{row:?}")),
        ] {
            if let Some(time) = seek {
                h.view.update(cx, |v, cx| {
                    v.editor.seek_timeline(document, time).unwrap();
                    v.redraw(cx);
                });
                w.render_frame(cx);
            }
            let editor = &h.view.read(cx).editor;
            let projection = editor.timeline_projection().unwrap();
            let track = &projection.channel(&channel).unwrap().tracks[0];
            let animation = editor.animation().unwrap();
            let time = timeline_time(
                f64::from(animation.edit_time),
                projection.fps,
                editor.timeline_view().unwrap().snap,
            )
            .unwrap();
            let raw = projection
                .raw_value(&channel, Some(track), f64::from(time))
                .unwrap();
            if seek.is_none() {
                assert!((shown - raw).abs() > 0.01);
            }
            let history = editor.document().unwrap().history_lengths().0;
            assert_eq!(editor.motion_field_key_at_head(&channel), Some(false));
            assert_ne!(w.find(button.clone()).disabled(), Some(true));
            w.click(button.clone(), cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(
                editor.animation().unwrap().preview_mode,
                AnimationPreviewMode::Editing
            );
            assert_eq!(editor.document().unwrap().history_lengths().0, history + 1);
            assert_eq!(editor.motion_field_key_at_head(&channel), Some(true));
            let projection = editor.timeline_projection().unwrap();
            let keys = projection.tracks[track].visible_keys(f64::from(time), f64::from(time));
            assert_eq!(keys.len(), 1);
            assert!((keys[0].value - raw).abs() < 1e-5);
            assert_eq!(
                w.find(button.clone()).label(),
                Some(rust_i18n::t!("timeline.key_remove").as_ref())
            );
            w.click(button, cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(editor.motion_field_key_at_head(&channel), Some(false));
            assert_eq!(editor.document().unwrap().history_lengths().0, history + 2);
            assert_eq!(
                editor.timeline_projection().unwrap().tracks[track]
                    .keys
                    .len(),
                2
            );
        }
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        assert_eq!(h.editor(cx).motion_field_key_at_head(&channel), Some(true));
    });
}

#[gpui_kit::test]
fn function_editor_vertex_drag(cx: &mut TestAppContext) {
    use super::super::slide_number_input::{press, release, slide};
    use zipzi_editor_core::{AnimationPreviewMode, EditorCommand, ObjectKind, TimelineChannelId};
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = super::super::setup_function_document(cx, document, assets);
    let mesh = document_fixture::object(ObjectKind::Mesh, 909);
    let channel = TimelineChannelId::Property(StateProperty::MeshGeometry {
        mesh: mesh.id.clone(),
    });
    let mut evaluator = AnimationEvaluator::default();
    let (worker, _results) = crate::animation::AnimationWorker::start();
    let (origin, start, vertex, scale, history) = h.in_window(cx, |window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        let (frame, t, _) = h.view.update(cx, |view, cx| {
            view.presentation.animation_worker = Some(worker);
            let e = &mut view.editor;
            let doc = e.active_id().unwrap();
            e.pause_animation();
            e.seek_timeline(doc, 0.5).unwrap();
            e.set_animation_preview_mode(doc, AnimationPreviewMode::Editing)
                .unwrap();
            let b = e.primary_viewport_binding().unwrap();
            e.set_viewport_zoom(b, 0.5, None).unwrap();
            e.select_workspace_objects(doc, vec![mesh.clone()]).unwrap();
            view.redraw(cx);
            present_motion(view, cx, &mut evaluator)
        });
        window.render_frame(cx);
        let e = &h.view.read(cx).editor;
        let history = e.document().unwrap().history_lengths();
        let body = window.find("canvas-body").bounds();
        let overlay = e.animation_object_overlay(frame);
        assert!(overlay.vertices.iter().all(|v| !v.selected));
        // Vertex 0 has Glue. Use an unbound vertex for the 1:1 inspector delta.
        let v = &overlay.vertices[1];
        assert!(v.editable);
        let origin = body.origin + point(px(v.position.x), px(v.position.y));
        assert!(body.contains(&origin));
        let start = e.mesh_deform_position(&mesh.id, v.id, None, 0.5).unwrap();
        window.simulate_mouse_move(origin, cx);
        window.render_frame(cx);
        let hovered = h.editor(cx).animation_object_overlay(frame);
        assert!(hovered.vertices.iter().any(|p| p.id == v.id && p.hovered));
        press(window, origin, cx);
        release(window, origin, cx);
        window.render_frame(cx);
        let e = &h.view.read(cx).editor;
        assert_eq!(e.mesh_deform_target(&mesh.id, None), Some((v.id, None)));
        assert_eq!(
            e.animation().unwrap().preview_mode,
            AnimationPreviewMode::Editing
        );
        assert!(e.timeline_edit().is_none());
        assert_eq!(e.motion_field_key_at_head(&channel), None);
        assert_eq!(e.document().unwrap().history_lengths(), history);
        let other = overlay.vertices[2].position;
        let second = body.origin + point(px(other.x), px(other.y));
        super::super::slide_number_input::press_with_modifiers(
            window,
            second,
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        release(window, second, cx);
        window.render_frame(cx);
        let e = &h.view.read(cx).editor;
        assert_eq!(e.canvas_components().len(), 2);
        assert!(e.timeline_edit().is_none());
        (origin, start, v.id, t.scale, history)
    });
    for commit in [false, true] {
        let mut previous = None;
        let mut renders = None;
        let mut rows = None;
        for dx in [8., 14., 20.] {
            h.in_window(cx, |window, cx| {
                if previous.is_none() {
                    press(window, origin, cx);
                    assert!(h.editor(cx).timeline_edit().is_none());
                    // Reverse the drag through its origin without releasing the mouse.
                    slide(window, origin - point(px(12.), px(0.)), false, cx);
                    assert!(h.editor(cx).timeline_edit().is_some());
                    slide(window, origin, false, cx);
                    let e = &h.view.read(cx).editor;
                    assert!(e.timeline_edit().is_none());
                    assert_eq!(
                        e.animation().unwrap().preview_mode,
                        AnimationPreviewMode::Editing
                    );
                    assert_eq!(e.document().unwrap().history_lengths(), history);
                }
                slide(window, origin + point(px(dx), px(-6.)), false, cx);
                h.view
                    .update(cx, |view, cx| present_motion(view, cx, &mut evaluator));
            });
            h.in_window(cx, |window, cx| {
                window.draw(cx).clear(cx);
                let view = h.view.read(cx);
                let frame = view.animation_frame().unwrap().state.viewport;
                let e = &view.editor;
                let edit = e
                    .timeline_edit()
                    .unwrap_or_else(|| panic!("move failed: {:?}", view.feedback.error));
                assert_eq!(frame.content.candidate, Some(edit.identity));
                if let Some((id, revision)) = previous {
                    assert_eq!(edit.identity.edit, id);
                    assert!(edit.identity.revision > revision);
                }
                previous = Some((edit.identity.edit, edit.identity.revision));
                let projection = e.timeline_projection().unwrap();
                assert!(std::sync::Arc::ptr_eq(
                    rows.get_or_insert_with(|| projection.rows.clone()),
                    &projection.rows
                ));
                let overlay = e.animation_object_overlay(frame);
                assert_eq!(overlay.vertices.iter().filter(|v| v.selected).count(), 2);
                let p = overlay
                    .vertices
                    .iter()
                    .find(|v| v.selected && v.id == vertex)
                    .unwrap();
                let expected =
                    origin + point(px(dx), px(-6.)) - window.find("canvas-body").bounds().origin;
                assert!((px(p.position.x) - expected.x).abs() < px(0.01));
                assert!((px(p.position.y) - expected.y).abs() < px(0.01));
                let x = view
                    .dock
                    .as_ref()
                    .unwrap()
                    .properties
                    .read(cx)
                    .field_input(crate::properties::timeline::MESH_X.key)
                    .read(cx)
                    .value()
                    .parse::<f32>()
                    .unwrap();
                assert!(
                    (x - start.x - dx / scale).abs() < 0.01,
                    "Inspector x = {x}, start = {start:?}, dx = {dx}, scale = {scale}"
                );
                let count = view.feedback.bar.read(cx).renders();
                if dx == 14. {
                    renders = Some(count);
                }
                if dx == 20. {
                    assert_eq!(renders, Some(count));
                }
                assert_eq!(e.document().unwrap().history_lengths(), history);
            });
            if dx == 8. {
                // First insertion reveals a new track. Drain its deferred scroll before measuring.
                cx.run_until_parked();
            }
        }
        h.in_window(cx, |window, cx| {
            if !commit {
                window.press("escape", cx);
            }
            release(window, origin + point(px(20.), px(-6.)), cx);
            h.view.update(cx, |view, cx| {
                let e = &mut view.editor;
                assert!(e.timeline_edit().is_none());
                if commit {
                    assert_eq!(e.motion_field_key_at_head(&channel), Some(true));
                    let next = e.mesh_deform_position(&mesh.id, vertex, None, 0.5).unwrap();
                    assert!((next.x - start.x - 20. / scale).abs() < 0.01);
                    assert!((next.y - start.y - 6. / scale).abs() < 0.01);
                    assert_eq!(e.document().unwrap().history_lengths().0, history.0 + 1);
                    e.execute(EditorCommand::Undo).unwrap();
                } else {
                    assert_eq!(
                        e.animation().unwrap().preview_mode,
                        AnimationPreviewMode::Editing
                    );
                    assert_eq!(e.document().unwrap().history_lengths(), history);
                }
                assert_eq!(e.motion_field_key_at_head(&channel), None);
                assert_eq!(
                    e.mesh_deform_position(&mesh.id, vertex, None, 0.5).unwrap(),
                    start
                );
                present_motion(view, cx, &mut evaluator);
            });
            window.render_frame(cx);
        });
    }
    h.in_window(cx, |window, cx| {
        window.press("k", cx);
        window.render_frame(cx);
        window.press("k", cx);
        let view = h.view.read(cx);
        assert_eq!(
            view.editor.motion_field_key_at_head(&channel),
            Some(true),
            "{:?}",
            view.feedback.error
        );
        assert_eq!(
            view.editor.document().unwrap().history_lengths().0,
            history.0 + 1
        );
        assert_eq!(
            view.editor
                .mesh_deform_position(&mesh.id, vertex, None, 0.5)
                .unwrap(),
            start
        );
    });
}

#[gpui_kit::test]
fn function_editor_independent_curve(cx: &mut TestAppContext) {
    use super::super::slide_number_input::{press, release, slide};
    use gpui_kit::RelativeMouseMoveEvent;
    use zipzi_editor_core::{EditorCommand, TimelineCommand};
    let (doc, assets) = document_fixture::animation_document().unwrap();
    let parameter = doc.parameters()[0].id.clone();
    let model = doc.skeletal_document();
    let source = model.motion(&model.motion_order()[1]).unwrap().tracks[0]
        .id
        .clone();
    let h = super::super::setup_function_document(cx, doc, assets);
    let mut evaluator = AnimationEvaluator::default();
    let (key, history) = h.in_window(cx, |window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.click(("animation-motion", 0usize), cx);
        h.view.update(cx, |view, cx| {
            let editor = &mut view.editor;
            let id = editor.active_id().unwrap();
            let track = model.motion(&model.motion_order()[0]).unwrap().tracks[0]
                .id
                .clone();
            editor
                .execute_timeline(
                    id,
                    TimelineCommand::CurveSource {
                        track: track.clone(),
                        source_track: Some(source.clone()),
                    },
                )
                .unwrap();
            let key = editor.timeline_projection().unwrap().tracks[&track].keys[0]
                .reference
                .clone();
            editor
                .reveal_timeline_keys(id, std::slice::from_ref(&key))
                .unwrap();
            let history = editor.document().unwrap().history_lengths();
            present_motion(view, cx, &mut evaluator);
            view.redraw(cx);
            (key, history)
        })
    });
    let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = notifications.clone();
    let _observer =
        cx.update(|cx| cx.observe(&h.view, move |_, _| observed.set(observed.get() + 1)));
    for commit in [false, true] {
        cx.run_until_parked();
        let origin = h.in_window(cx, |window, cx| {
            window.render_frame(cx);
            let input = "property-input-independent_value";
            super::super::properties::reveal(window, input, cx);
            let origin = window
                .within(input)
                .find("slide-number-input")
                .bounds()
                .center();
            press(window, origin, cx);
            assert!(h.editor(cx).timeline_edit().is_none());
            origin
        });
        let before_moves = notifications.get();
        let mut previous = 0.;
        let mut rows = None;
        for dx in [16., 32.] {
            h.in_window(cx, |window, cx| {
                if dx == 16. {
                    slide(window, origin + point(px(dx), px(0.)), false, cx);
                } else {
                    window.dispatch_event(
                        RelativeMouseMoveEvent {
                            delta: point(px(16.), px(0.)),
                            pressed_button: Some(MouseButton::Left),
                            modifiers: Default::default(),
                        }
                        .to_platform_input(),
                        cx,
                    );
                }
            });
            cx.run_until_parked();
            previous = h.view.update(cx, |view, cx| {
                let projection = view.editor.timeline_projection().unwrap();
                if let Some(rows) = &rows {
                    assert!(std::sync::Arc::ptr_eq(rows, &projection.rows));
                }
                rows = Some(projection.rows.clone());
                let value = projection.key(&key).unwrap().value;
                assert!(
                    value > previous,
                    "value {value} after {previous}, error {:?}",
                    view.feedback.error
                );
                let candidate = view.editor.timeline_edit().unwrap().identity;
                assert_eq!(view.editor.document().unwrap().history_lengths(), history);
                present_motion(view, cx, &mut evaluator);
                assert_eq!(
                    view.animation_frame()
                        .unwrap()
                        .state
                        .viewport
                        .content
                        .candidate,
                    Some(candidate)
                );
                assert!(
                    (view.displayed_animation().unwrap().parameters[&parameter] - value).abs()
                        < 0.001
                );
                let properties = view.dock.as_ref().unwrap().properties.read(cx);
                let field = properties.field_input(crate::properties::timeline::LOCAL_VALUE.key);
                assert!((field.read(cx).value().parse::<f32>().unwrap() - value).abs() < 0.001);
                value
            });
        }
        assert_eq!(notifications.get(), before_moves);
        h.in_window(cx, |window, cx| {
            if !commit {
                window.press("escape", cx);
            }
            release(window, origin + point(px(16.), px(0.)), cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        h.view.update(cx, |view, cx| {
            assert!(view.editor.timeline_edit().is_none());
            if commit {
                let doc = view.editor.document().unwrap();
                assert_eq!(doc.history_lengths().0, history.0 + 1);
                let state = doc.skeletal_document();
                assert_eq!(state.motion_curve_peer(&key.track_id), None);
                assert_eq!(
                    state.motion(&model.motion_order()[1]).unwrap().tracks[0]
                        .initial
                        .value,
                    0.
                );
                assert_eq!(
                    view.editor
                        .timeline_projection()
                        .unwrap()
                        .key(&key)
                        .unwrap()
                        .value,
                    previous
                );
                view.editor.execute(EditorCommand::Undo).unwrap();
                view.redraw(cx);
            } else {
                assert_eq!(view.editor.document().unwrap().history_lengths(), history);
            }
            let state = view.editor.document().unwrap().skeletal_document();
            assert_eq!(
                state.motion_curve_peer(&key.track_id),
                Some(source.as_str())
            );
            assert_eq!(
                view.editor
                    .timeline_projection()
                    .unwrap()
                    .key(&key)
                    .unwrap()
                    .value,
                0.
            );
        });
    }
}

#[gpui_kit::test]
fn expression_table_without_any_motion_edits_blend_and_undo(cx: &mut TestAppContext) {
    use zipzi_core::document::ExpressionBlend;
    use zipzi_editor_core::{EditorCommand, ObjectKind as K, ObjectRef};
    let (mut doc, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    assert!(doc.motion_resources().is_empty());
    let plan = doc
        .plan_animation_resource_creation(K::Expression, "Look".into(), None)
        .unwrap();
    doc.execute_animation_library(&plan).unwrap();
    let id = doc.expression_resources()[0].id.clone();
    let plan = doc
        .plan_animation_resource_creation(
            K::ExpressionEntry,
            "Entry".into(),
            Some(&ObjectRef::new(K::Expression, &id)),
        )
        .unwrap();
    doc.execute_animation_library(&plan).unwrap();
    let entry = doc.expression_definition(&id).unwrap().entries[0]
        .id
        .clone();
    let h = setup_function_document(cx, doc, assets);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            v.editor
                .open_expression(v.editor.active_id().unwrap(), &id)
                .unwrap();
            assert!(v.editor.animation().unwrap().motion.is_none());
            assert!(v.editor.animation().unwrap().preview_expression().is_none());
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert!(w.try_find("timeline-graph").is_none());
        w.click(format!("expression-blend-{entry}"), cx);
        w.render_frame(cx);
        w.click("entry-blend-Overwrite", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, _| {
            let blend = |v: &crate::EditorView| {
                v.editor
                    .document()
                    .unwrap()
                    .expression_entry(&entry)
                    .unwrap()
                    .1
                    .blend
            };
            assert_eq!(blend(v), Some(ExpressionBlend::Overwrite));
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert_ne!(blend(v), Some(ExpressionBlend::Overwrite));
        });
    });
}
