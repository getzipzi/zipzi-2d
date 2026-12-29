//! Fast work-count regressions, using synthetic data and no wall-clock budgets.
//! Keep functional assertions alongside work limits so skipping updates cannot pass.
use zipzi_core::function::PropertyKey as StateProperty;
mod animation_export;
mod animation_pose;
mod bone_bezier;
mod bone_keyform;
mod bone_weights;
mod constraint_workflow;
mod create_bones;
mod function;
mod motion_duration;
mod playback;
mod skinned_mesh;
mod timeline_item_column;

use super::{setup, setup_with_document};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext as _, TestAppContext};
use zipzi_editor_core::property as schema;

fn present_bone_preview(h: &super::Harness, cx: &mut TestAppContext) -> bool {
    cx.run_until_parked();
    h.in_window(cx, |window, cx| {
        let presented = h.view.update(cx, |view, cx| {
            let Some(request) = view.presentation.requests.as_ref().unwrap().take_pending() else {
                return false;
            };
            view.receive_viewport_frame_in(
                crate::preview::Frame {
                    binding: Some(request.binding),
                    trace_id: request.trace_id,
                    revision: request.revision,
                    canvas: request.canvas,
                    animation: None,
                    stats: Default::default(),
                    image: Ok(crate::preview::test_image()),
                },
                Some(window),
                cx,
            );
            true
        });
        window.render_frame(cx);
        presented
    })
}

#[gpui_kit::test]
fn bone_shear_drag_updates_one_field_and_the_presented_axis(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{CanvasGestureKind, EditorCommand};

    let (mut document, assets, object) = super::properties::bone_document();
    document.navigate(object.clone()).unwrap();
    let h = setup_with_document(cx, document, assets);
    super::scene_creation_commands::expand_bone_section(&h, "skeletal.bone_transform", cx);
    super::properties::show(&h, "property-input-shear_y", cx);
    let panel = h.view.update(cx, |view, cx| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        view.editor
            .execute(EditorCommand::SelectObject(object.clone()))
            .unwrap();
        view.editor.reset_view();
        view.redraw(cx);
        view.dock.as_ref().unwrap().properties.clone()
    });
    let angle = |view: &crate::EditorView| {
        view.editor
            .document()
            .unwrap()
            .view()
            .model()
            .bone(&object.id)
            .unwrap()
            .setup
            .shear_y
    };
    super::canvas::common::present_canvas(&h, cx);
    for cancel in [true, false] {
        let (root, radius) = h.in_window(cx, |window, cx| {
            let overlay = h.editor(cx).overlay();
            let grips = overlay.bone_shear_handles.unwrap();
            let origin = window.find("canvas-body").bounds().origin;
            let root = origin + point(px(grips.origin.x), px(grips.origin.y));
            press(window, origin + point(px(grips.y.x), px(grips.y.y)), cx);
            assert_eq!(
                h.editor(cx).overlay().feedback.active_gesture,
                Some(CanvasGestureKind::BoneShearY)
            );
            assert_eq!(angle(h.view.read(cx)), 0.);
            (root, grips.origin.y - grips.y.y)
        });
        let position = |degrees: f32| {
            let (s, c) = degrees.to_radians().sin_cos();
            root - point(px(s * radius), px(c * radius))
        };
        h.in_window(cx, |window, cx| slide(window, position(5.), false, cx));
        assert!(present_bone_preview(&h, cx));
        cx.run_until_parked();
        let notifications = Rc::new(Cell::new(0));
        let observed = notifications.clone();
        let owner =
            cx.update(|cx| cx.observe(&h.view, move |_, _| observed.set(observed.get() + 1)));
        let observed = notifications.clone();
        let properties =
            cx.update(|cx| cx.observe(&panel, move |_, _| observed.set(observed.get() + 1)));
        let (projections, choices, _) = panel.read_with(cx, |panel, _| panel.work_counts());
        for degrees in [10., -20., 30.] {
            let work = h.in_window(cx, |window, cx| {
                let capture = zipzi_core::benchmark::Capture::start();
                slide(window, position(degrees), false, cx);
                capture.finish()
            });
            assert!(present_bone_preview(&h, cx));
            cx.run_until_parked();
            h.view.read_with(cx, |view, cx| {
                let doc = view.editor.document().unwrap();
                assert!(doc.has_pending_edit());
                assert_eq!(doc.history_lengths(), (0, 0));
                assert!((angle(view) - degrees).abs() < 0.001);
                let field = panel.read(cx).field_input(schema::bone::SHEAR_Y.key);
                let shown = field.read(cx).value().parse::<f32>().unwrap();
                assert!((shown - degrees).abs() < 0.001, "{shown} vs {degrees}");
                let grips = view.editor.overlay().bone_shear_handles.unwrap();
                assert!(
                    (grips.origin.x - grips.y.x - radius * degrees.to_radians().sin()).abs()
                        < 0.001
                );
                assert_eq!(grips.x.y, grips.origin.y);
            });
            assert_eq!(work["core.evaluate"].calls, 1);
            assert!(!work.contains_key("editor.object_index_build"));
            assert!(!work.contains_key("editor.canvas_topology_build"));
        }
        assert_eq!(notifications.get(), 0);
        let (after_projections, after_choices, _) =
            panel.read_with(cx, |panel, _| panel.work_counts());
        assert_eq!((after_projections, after_choices), (projections, choices));
        drop((owner, properties));
        h.in_window(cx, |window, cx| {
            if cancel {
                window.press("escape", cx);
            }
            release(window, position(30.), cx);
        });
        present_bone_preview(&h, cx);
        h.view.update(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert!(!doc.has_pending_edit());
            assert_eq!(doc.history_lengths().0, usize::from(!cancel));
            if !cancel {
                assert!((angle(view) - 30.).abs() < 0.001);
                view.editor.execute(EditorCommand::Undo).unwrap();
            }
            assert_eq!(angle(view), 0.);
        });
    }
}

#[gpui_kit::test]
fn signed_bone_scale_input_and_canvas_drag_share_the_existing_preview(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{EditorCommand, PropertyValue};
    let (mut document, assets, object) = super::properties::bone_document();
    document.navigate(object.clone()).unwrap();
    let h = setup_with_document(cx, document, assets);
    let scale = |view: &crate::EditorView| {
        view.editor
            .document()
            .unwrap()
            .view()
            .model()
            .bone(&object.id)
            .unwrap()
            .setup
            .scale_x
    };
    super::scene_creation_commands::expand_bone_section(&h, "skeletal.bone_transform", cx);
    super::properties::fill(&h, "property-input-scale_x", "-1.25", cx);
    h.in_window(cx, |window, cx| {
        use gpui_kit::component::WindowExt as _;
        assert_eq!(
            window.focused_input(cx).unwrap().value(cx).as_ref(),
            "-1.25"
        );
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let panel = h.in_window(cx, |window, cx| {
        window.render_frame(cx);
        h.view.update(cx, |view, cx| {
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
            let doc = view.editor.document().unwrap();
            assert_eq!(
                doc.property_values(&object).unwrap()[&schema::bone::SCALE_X.key],
                PropertyValue::Float(-1.25)
            );
            assert_eq!(doc.history_lengths(), (1, 0));
            view.presentation._frames = None;
            view.presentation.requests = Some(crate::preview::RequestSender::deferred());
            view.editor
                .execute(EditorCommand::SelectObject(object.clone()))
                .unwrap();
            view.editor.reset_view();
            view.redraw(cx);
            view.dock.as_ref().unwrap().properties.clone()
        })
    });
    let present = |cx: &mut TestAppContext| present_bone_preview(&h, cx);
    super::canvas::common::present_canvas(&h, cx);
    for cancel in [true, false] {
        let (center, tip, span) = h.in_window(cx, |window, cx| {
            let overlay = h.editor(cx).overlay();
            let (a, b) = overlay.bone_scale_edges.unwrap()[0];
            let tip = zipzi_editor_core::ViewportPoint {
                x: (a.x + b.x) * 0.5,
                y: (a.y + b.y) * 0.5,
            };
            let root = overlay.bones.iter().find(|b| b.selected).unwrap().origin;
            let span = (tip.x - root.x).hypot(tip.y - root.y) - 48.;
            let bounds = window.find("canvas-body").bounds();
            let origin = bounds.origin;
            let center = origin + point(px(root.x - 48.), px(root.y));
            let tip = origin + point(px(tip.x), px(tip.y));
            assert!(bounds.contains(&tip), "{tip:?} outside {bounds:?}");
            press(window, tip, cx);
            assert_eq!(scale(h.view.read(cx)), -1.25);
            assert!(h.editor(cx).viewport_interaction_binding().is_some());
            (center, tip, span)
        });
        // The first move opens the draft. Measure updates after its
        // initial frame, and check the release and cancellation separately.
        h.in_window(cx, |window, cx| {
            slide(window, center + (tip - center) * 1.1, false, cx)
        });
        assert!(present(cx));
        cx.run_until_parked();
        assert!((h.view.read_with(cx, |view, _| scale(view)) + 1.375).abs() < 0.00001);
        let notifications = Rc::new(Cell::new(0));
        let observed = notifications.clone();
        let owner =
            cx.update(|cx| cx.observe(&h.view, move |_, _| observed.set(observed.get() + 1)));
        let position =
            |ratio: f32| center + point((tip.x - center.x) * ratio, (tip.y - center.y) * ratio);
        for ratio in [1.5, 0.5, -0.25, 2.] {
            let work = h.in_window(cx, |window, cx| {
                let capture = zipzi_core::benchmark::Capture::start();
                slide(window, position(ratio), false, cx);
                capture.finish()
            });
            assert!(
                present(cx),
                "ratio {ratio}, candidate {}",
                h.view.read_with(cx, |view, _| scale(view))
            );
            cx.run_until_parked();
            h.view.read_with(cx, |view, _| {
                assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                let doc = view.editor.document().unwrap();
                let expected = -1.25 * ratio;
                let candidate = scale(view);
                assert!(
                    (candidate - expected).abs() < 0.00001,
                    "{candidate} vs {expected}"
                );
                assert!(doc.has_pending_edit());
                assert_eq!(doc.history_lengths(), (1, 0));
                let canvas = &view.modeling_frame().unwrap().canvas;
                let pose = canvas
                    .geometry
                    .source
                    .viewport_frame
                    .bones
                    .iter()
                    .find(|deformer| deformer.id == object.id)
                    .unwrap();
                assert_eq!(pose.x_axis[0] as f32, candidate);
                let overlay = view.editor.overlay();
                let (a, b) = overlay.bone_scale_edges.unwrap()[0];
                let root = overlay.bones.iter().find(|b| b.selected).unwrap().origin;
                let length = ((a.x + b.x) * 0.5 - root.x).hypot((a.y + b.y) * 0.5 - root.y) - 48.;
                assert!((length - span * (candidate / -1.25).abs()).abs() < 0.001);
            });
            assert_eq!(work["core.evaluate"].calls, 1, "{work:?}");
            assert!(!work.contains_key("editor.object_index_build"), "{work:?}");
            assert!(
                !work.contains_key("editor.canvas_topology_build"),
                "{work:?}"
            );
        }
        assert_eq!(notifications.get(), 0);
        drop(owner);
        h.in_window(cx, |window, cx| {
            if cancel {
                window.press("escape", cx);
            }
            release(window, position(2.), cx);
        });
        present(cx);
        h.view.update(cx, |view, cx| {
            let doc = view.editor.document().unwrap();
            assert!(!doc.has_pending_edit());
            assert_eq!(doc.history_lengths(), (if cancel { 1 } else { 2 }, 0));
            assert!((scale(view) - if cancel { -1.25 } else { -2.5 }).abs() < 0.00001);
            let input = panel.read(cx).field_input(schema::bone::SCALE_X.key);
            let shown = input.read(cx).value().parse::<f32>().unwrap();
            assert!((shown - scale(view)).abs() < 0.00001);
            if !cancel {
                view.editor.execute(EditorCommand::Undo).unwrap();
                assert_eq!(scale(view), -1.25);
                view.editor.execute(EditorCommand::Undo).unwrap();
                assert_eq!(scale(view), 1.);
                view.redraw(cx);
            }
        });
    }
}

#[gpui_kit::test]
fn selection_refreshes_displayed_tree_and_defers_hidden_panel(cx: &mut TestAppContext) {
    use gpui_kit::component::dock::{DockPlacement, InsertTarget, PanelId};
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef, PanelKind};

    let (mut document, assets) =
        super::document_fixture::sample_document_with_two_layers().unwrap();
    let mesh = ObjectRef::new(
        ObjectKind::Mesh,
        &document.skeletal_document().mesh_order()[0],
    );
    document.select_objects(Vec::new()).unwrap();
    let h = setup_with_document(cx, document, assets);
    let hidden = PanelKind::Constraints;
    h.update_view(cx, |view, window, cx| {
        let dock = view.dock.as_ref().unwrap();
        let tree = PanelId::from(dock.part_tree.entity_id());
        let constraint = PanelId::from(dock.document_panels[&hidden].entity_id());
        let node = [
            DockPlacement::Left,
            DockPlacement::Center,
            DockPlacement::Right,
        ]
        .into_iter()
        .find_map(|region| dock.area.read(cx).layout(region)?.find_panel_node(tree))
        .unwrap();
        let target = InsertTarget::Tabs {
            node,
            ix: None,
            activate: false,
        };
        if dock.contains(hidden, cx) {
            dock.area.update(cx, |area, cx| {
                area.move_panel(constraint, target, window, cx)
            });
        } else {
            dock.show(hidden, Some(target), window, cx);
        }
        dock.area
            .update(cx, |area, cx| area.select_panel(tree, window, cx));
        assert!(dock.contains(hidden, cx));
        assert!(!dock.displayed(hidden, cx));
    });
    cx.run_until_parked();
    let (constraints, tree) = h.view.read_with(cx, |view, cx| {
        let dock = view.dock.as_ref().unwrap();
        assert!(dock.displayed(PanelKind::PartsTree, cx));
        (
            dock.document_panels[&hidden].clone(),
            dock.part_tree.clone(),
        )
    });
    let tree_updates = Rc::new(Cell::new(0));
    let hidden_updates = Rc::new(Cell::new(0));
    let _subscriptions = cx.update(|cx| {
        let visible = tree_updates.clone();
        let hidden = hidden_updates.clone();
        [
            cx.observe(&tree, move |_, _| visible.set(visible.get() + 1)),
            cx.observe(&constraints, move |_, _| hidden.set(hidden.get() + 1)),
        ]
    });
    h.view.update(cx, |view, cx| {
        view.editor
            .execute(EditorCommand::SelectObject(mesh))
            .unwrap();
        view.redraw(cx);
    });
    cx.run_until_parked();
    assert!(tree_updates.get() > 0);
    assert_eq!(hidden_updates.get(), 0);

    h.update_view(cx, |view, window, cx| {
        view.dock.as_ref().unwrap().show(hidden, None, window, cx);
    });
    cx.run_until_parked();
    assert!(hidden_updates.get() > 0);
}

#[gpui_kit::test]
fn tree_lock_leaves_an_idle_canvas_untouched(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{ObjectKind, ObjectRef};

    let (mut doc, assets) = super::document_fixture::sample_document_with_two_layers().unwrap();
    let mesh = ObjectRef::new(ObjectKind::Mesh, &doc.skeletal_document().mesh_order()[0]);
    doc.set_object_property(&mesh, "draw_order", 100.into())
        .unwrap();
    doc.select_objects(Vec::new()).unwrap();
    let h = setup_with_document(cx, doc, assets);
    let canvas = h.view.update(cx, |view, _| {
        view.presentation._frames = None;
        let requests = crate::preview::RequestSender::deferred();
        view.presentation.requests = Some(requests);
        view.dock.as_ref().unwrap().active_viewport().clone()
    });
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let count = notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&canvas, move |_, _| count.set(count.get() + 1)));
    h.in_window(cx, |window, cx| {
        window.click(format!("parts-lock-{}", mesh.id), cx);
    });
    cx.run_until_parked();
    assert!(h.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().object_state(&mesh).locked()
    }));
    assert_eq!(notifications.get(), 0);
}

#[gpui_kit::test]
fn tree_state_buttons_refresh_the_tree_and_canvas_without_notifying_the_owner(
    cx: &mut TestAppContext,
) {
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{ObjectKind, ObjectRef};

    let (mut doc, assets) = super::document_fixture::sample_document_with_two_layers().unwrap();
    let model = doc.skeletal_document();
    let ids = model.mesh_order();
    let selected = ObjectRef::new(ObjectKind::Mesh, &ids[0]);
    let other = ObjectRef::new(ObjectKind::Mesh, &ids[1]);
    // The unsaved indicator is already shown before measuring either button.
    doc.set_object_property(&selected, "draw_order", 100.into())
        .unwrap();
    assert!(doc.modified());
    doc.select_object(selected).unwrap();
    let h = setup_with_document(cx, doc, assets);
    let properties = h.view.update(cx, |view, _| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        view.dock.as_ref().unwrap().properties.clone()
    });
    h.in_window(cx, |window, cx| window.render_frame(cx));
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        view.presentation.requests.as_ref().unwrap().take_pending();
    });
    let owner_notifications = Rc::new(Cell::new(0));
    let property_notifications = Rc::new(Cell::new(0));
    let (owner_count, property_count) =
        (owner_notifications.clone(), property_notifications.clone());
    let (_owner, _properties) = cx.update(|cx| {
        (
            cx.observe(&h.view, move |_, _| owner_count.set(owner_count.get() + 1)),
            cx.observe(&properties, move |_, _| {
                property_count.set(property_count.get() + 1)
            }),
        )
    });

    h.in_window(cx, |window, cx| {
        window.click(format!("parts-lock-{}", other.id), cx);
        h.view.read_with(cx, |view, _| {
            assert!(
                view.editor
                    .document()
                    .unwrap()
                    .object_state(&other)
                    .locked()
            );
            assert!(
                view.presentation
                    .requests
                    .as_ref()
                    .unwrap()
                    .take_pending()
                    .is_none()
            );
        });
        window.render_frame(cx);
        window.click(format!("parts-vis-{}", other.id), cx);
        h.view.update(cx, |view, cx| {
            assert!(
                !view
                    .editor
                    .document()
                    .unwrap()
                    .object_state(&other)
                    .visible()
            );
            let request = view
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .unwrap();
            view.receive_viewport_frame(
                crate::preview::Frame {
                    binding: Some(request.binding),
                    trace_id: request.trace_id,
                    revision: request.revision,
                    canvas: request.canvas,
                    animation: None,
                    stats: (0, 0, 0),
                    image: Ok(crate::preview::test_image()),
                },
                cx,
            );
            assert!(
                !view
                    .modeling_frame()
                    .unwrap()
                    .canvas
                    .geometry
                    .mesh_visible(&other.id),
            );
        });
    });
    cx.run_until_parked();
    assert_eq!(owner_notifications.get(), 0);
    assert_eq!(property_notifications.get(), 0);
}

#[gpui_kit::test]
fn parameter_group_display_color_previews_on_the_full_header_row(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{Hsla, point, solid_background};
    use std::sync::Arc;
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};

    let (doc, assets) = super::document_fixture::sample_document_with_parameter_groups().unwrap();
    let groups = doc.parameter_groups();
    let object = ObjectRef::new(ObjectKind::ParameterGroup, &groups[0].id);
    let group = format!("parameter-group-{}", object.id);
    let peer = format!("parameter-group-{}", groups[1].id);
    let h = setup_with_document(cx, doc, assets);
    h.in_window(cx, |window, cx| {
        window.activate_window();
        window.render_frame(cx);
        window.click(format!("parameter-group-name-{}", object.id), cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    let field = "property-color-display_color";
    super::properties::show(&h, field, cx);
    let (index, evaluations, history) = h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        (
            doc.object_index(),
            view.editor.evaluation_count(),
            doc.history_lengths(),
        )
    });
    let is_tinted = |window: &mut gpui_kit::Window, id: &str, color| {
        let bounds = window
            .find(id.to_owned())
            .bounds()
            .scale(window.scale_factor());
        let tint = Hsla::from(crate::theme::rgb8(color));
        let background = solid_background(tint.opacity(0.42));
        window
            .painted_quads()
            .iter()
            .any(|quad| quad.bounds == bounds && quad.background == background)
    };
    for commit in [false, true] {
        let track = h.in_window(cx, |window, cx| {
            window.click(field, cx);
            window.render_frame(cx);
            let track = window.find("color-picker-sv").bounds();
            press(window, track.center(), cx);
            track
        });
        let position = |x| point(track.left() + track.size.width * x, track.center().y);
        let mut last = None;
        for x in [0.39, 0.45, 0.51] {
            h.in_window(cx, |window, cx| {
                slide(window, position(x), false, cx);
            });
            cx.run_until_parked();
            h.in_window(cx, |window, cx| {
                window.render_frame(cx);
                let editor = &h.view.read(cx).editor;
                let doc = editor.document().unwrap();
                let color = doc.display_color(&object).unwrap();
                assert_ne!(last, Some(color));
                assert!(is_tinted(window, &group, color));
                assert!(!is_tinted(window, &peer, color));
                assert!(Arc::ptr_eq(&doc.object_index(), &index));
                assert_eq!(editor.evaluation_count(), evaluations);
                assert_eq!(doc.history_lengths(), history);
                last = Some(color);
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
            let doc = h.document(cx);
            assert_eq!(doc.display_color(&object), if commit { last } else { None });
            assert_eq!(is_tinted(window, &group, last.unwrap()), commit);
        });
    }
    h.in_window(cx, |window, cx| {
        h.view.update(cx, |view, cx| {
            view.editor.execute(EditorCommand::Undo).unwrap();
            view.redraw(cx);
            assert_eq!(view.editor.document().unwrap().display_color(&object), None);
        });
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn object_display_color_previews_in_tree_and_viewport_without_evaluating_model(
    cx: &mut TestAppContext,
) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::point;
    use std::{cell::Cell, rc::Rc, sync::Arc};
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};

    let (mut doc, assets) = super::document_fixture::rectangle_document(false).unwrap();
    let object = ObjectRef::new(ObjectKind::Mesh, &doc.layers()[0].id);
    doc.navigate(object.clone()).unwrap();
    let h = setup_with_document(cx, doc, assets);
    h.update_view(cx, |view, window, cx| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        let preview = view.editor.preview().unwrap();
        let binding = preview.canvas.as_ref().unwrap().version.binding;
        view.receive_viewport_frame_in(
            crate::preview::Frame {
                binding: Some(binding),
                trace_id: 0,
                revision: preview.revision,
                canvas: preview.canvas,
                animation: None,
                stats: (0, 0, 0),
                image: Ok(crate::preview::test_image()),
            },
            Some(window),
            cx,
        );
    });
    let field = "property-color-display_color";
    super::properties::show(&h, field, cx);
    let key = schema::display_color::spec(object.kind).unwrap().key;
    let (index, evaluations) = h.view.read_with(cx, |view, _| {
        (
            view.editor.document().unwrap().object_index(),
            view.editor.evaluation_count(),
        )
    });
    let history = h.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().history_lengths()
    });
    for cancel in [true, false] {
        let track = h.in_window(cx, |window, cx| {
            window.click(field, cx);
            window.render_frame(cx);
            let track = window.find("color-picker-sv").bounds();
            press(window, track.center(), cx);
            track
        });
        cx.run_until_parked();
        let notifications = Rc::new(Cell::new(0));
        let notified = notifications.clone();
        let _subscription =
            cx.update(|cx| cx.observe(&h.view, move |_, _| notified.set(notified.get() + 1)));
        let position = |x| point(track.left() + track.size.width * x, track.center().y);
        let mut last = None;
        for x in [0.39, 0.45, 0.51] {
            h.in_window(cx, |window, cx| {
                slide(window, position(x), false, cx);
                window.render_frame(cx);
            });
            cx.run_until_parked();
            last = Some(h.view.read_with(cx, |view, cx| {
                let doc = view.editor.document().unwrap();
                let color = doc.display_color(&object).unwrap();
                assert_ne!(Some(color), last);
                let overlay = view.editor.overlay();
                assert!(overlay.mesh_styles.iter().any(|style| {
                    style.object == object
                        && style.display_color == Some(color)
                        && !style.lines.is_empty()
                }));
                fn tree_color(nodes: &[zipzi_editor_core::TreeNode], id: &str) -> Option<[u8; 3]> {
                    nodes.iter().find_map(|node| {
                        if node.id == id {
                            node.display_color
                        } else {
                            tree_color(&node.children, id)
                        }
                    })
                }
                assert_eq!(tree_color(&doc.part_tree(), &object.id), Some(color));
                let panel = view.dock.as_ref().unwrap().properties.read(cx);
                assert_eq!(
                    panel.color_value(key, cx).map(crate::theme::to_rgb8),
                    Some(color)
                );
                assert!(Arc::ptr_eq(&doc.object_index(), &index));
                assert_eq!(view.editor.evaluation_count(), evaluations);
                assert_eq!(doc.history_lengths(), history);
                assert!(
                    view.presentation
                        .requests
                        .as_ref()
                        .unwrap()
                        .take_pending()
                        .is_none()
                );
                color
            }));
        }
        assert_eq!(notifications.get(), 0);
        h.in_window(cx, |window, cx| {
            release(window, position(0.51), cx);
            if cancel {
                window.press("escape", cx);
            } else {
                window.click(field, cx);
            }
            window.render_frame(cx);
        });
        h.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.display_color(&object), if cancel { None } else { last });
            assert_eq!(doc.history_lengths(), (history.0 + usize::from(!cancel), 0));
        });
    }
    super::properties::show(&h, "property-color-display_color-reset", cx);
    h.in_window(cx, |window, cx| {
        window.click("property-color-display_color-reset", cx);
        window.render_frame(cx);
    });
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().display_color(&object), None);
    });
    for has_color in [true, false] {
        h.view.update(cx, |view, cx| {
            view.editor.execute(EditorCommand::Undo).unwrap();
            view.redraw(cx);
            assert_eq!(
                view.editor
                    .document()
                    .unwrap()
                    .display_color(&object)
                    .is_some(),
                has_color
            );
        });
    }
}

#[gpui_kit::test]
fn mesh_appearance_scrubs_keep_unrelated_editor_views_retained(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};

    let (doc, assets) = super::document_fixture::sample_document_with_two_layers().unwrap();
    let object = ObjectRef::new(ObjectKind::Mesh, &doc.layers()[0].id);
    check_mesh_appearance_scrub(doc, assets, object, cx);
}

#[gpui_kit::test]
fn mesh_appearance_scrubs_keep_unrelated_editor_views_retained_for_slot_members(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{Document, ObjectKind, ObjectRef};

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&path).unwrap();
    let model = doc.skeletal_document();
    let (_, member) = model.rig().unwrap().slot_members().next().unwrap();
    let mesh = member.mesh_id().unwrap();
    assert!(model.slot_for_mesh(mesh).is_some());
    check_mesh_appearance_scrub(
        doc,
        tempfile::tempdir().unwrap(),
        ObjectRef::new(ObjectKind::Mesh, mesh),
        cx,
    );
}

fn check_mesh_appearance_scrub(
    mut doc: zipzi_editor_core::Document,
    assets: tempfile::TempDir,
    object: zipzi_editor_core::ObjectRef,
    cx: &mut TestAppContext,
) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::EditorCommand;

    doc.navigate(object.clone()).unwrap();
    let opacity = |doc: &zipzi_editor_core::Document| {
        doc.skeletal_document()
            .mesh(&object.id)
            .unwrap()
            .appearance
            .opacity
    };
    let initial = opacity(&doc);
    let history = doc.history_lengths();
    let h = setup_with_document(cx, doc, assets);
    let panel = h.view.update(cx, |view, cx| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        view.sync_viewport_notice(cx);
        view.dock.as_ref().unwrap().properties.clone()
    });
    super::properties::show(&h, "property-input-opacity", cx);
    let baseline_view = h
        .view
        .read_with(cx, |view, _| view.editor.document().unwrap().view());
    let baseline = baseline_view.object_index();
    let origin = h.in_window(cx, |window, cx| {
        window.activate_window();
        let origin = window
            .within("property-input-opacity")
            .find("slide-number-input")
            .bounds()
            .center();
        press(window, origin, cx);
        origin
    });
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    let _observe =
        cx.update(|cx| cx.observe(&h.view, move |_, _| observed.set(observed.get() + 1)));
    let position = |sample| origin - point(px(sample as f32 * 12.), px(0.));
    let mut last = initial;
    for sample in 1..=6 {
        h.in_window(cx, |window, cx| {
            slide(window, position(sample), false, cx);
        });
        cx.run_until_parked();
        h.update_view(cx, |view, window, cx| {
            let doc = view.editor.document().unwrap();
            let candidate = opacity(doc);
            assert!(candidate < last);
            assert_eq!(doc.history_lengths(), history);
            let index_view = doc.view();
            let index = index_view.object_index();
            assert!(
                std::ptr::eq(
                    baseline.objects.first().unwrap(),
                    index.objects.first().unwrap(),
                ),
                "appearance preview rebuilt the object index"
            );
            assert_eq!(
                index_view.object_details_json(&object).unwrap()["appearance"]["opacity"],
                serde_json::json!(candidate),
            );
            assert_eq!(
                baseline_view.object_details_json(&object).unwrap()["appearance"]["opacity"],
                serde_json::json!(initial),
            );
            let request = view
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .unwrap();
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
                Some(window),
                cx,
            );
            let frame = &view
                .modeling_frame()
                .unwrap()
                .canvas
                .geometry
                .source
                .viewport_frame;
            let drawable = frame.drawables.iter().find(|d| d.id == object.id).unwrap();
            assert_eq!(drawable.opacity, candidate);
            let input = panel.read(cx).field_input(schema::mesh::OPACITY.key);
            let displayed = input.read(cx).value().parse::<f32>().unwrap() / 100.;
            assert!((displayed - candidate).abs() < 1e-6);
            assert!(view.feedback.error.is_none());
            last = candidate;
        });
        cx.run_until_parked();
    }
    assert_eq!(
        notifications.get(),
        0,
        "appearance preview invalidated the editor owner"
    );
    h.in_window(cx, |window, cx| {
        release(window, position(6), cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert!(!doc.has_pending_edit());
        assert_eq!(opacity(doc), last);
        assert_eq!(doc.history_lengths().0, history.0 + 1);
    });
    h.in_window(cx, |window, cx| {
        press(window, origin, cx);
        slide(window, position(3), false, cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert!(doc.has_pending_edit());
        assert_ne!(opacity(doc), last);
    });
    h.in_window(cx, |window, cx| {
        window.press("escape", cx);
        release(window, position(3), cx);
    });
    cx.run_until_parked();
    h.view.update(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert!(!doc.has_pending_edit());
        assert_eq!(opacity(doc), last);
        assert_eq!(doc.history_lengths().0, history.0 + 1);
        view.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(opacity(view.editor.document().unwrap()), initial);
    });
}

#[gpui_kit::test]
fn part_offscreen_opacity_scrub_updates_the_presented_frame_without_owner_notifications(
    cx: &mut TestAppContext,
) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{EditorCommand, ObjectKind};

    let (mut doc, assets) = super::document_fixture::sample_document_with_parts().unwrap();
    let part = super::document_fixture::object(ObjectKind::Part, 101);
    doc.set_object_property(&part, schema::part::OFFSCREEN.path, serde_json::json!(true))
        .unwrap();
    doc.navigate(part.clone()).unwrap();
    let history = doc.history_lengths();
    let h = setup_with_document(cx, doc, assets);
    let panel = h.view.update(cx, |v, cx| {
        v.presentation._frames = None;
        v.presentation.requests = Some(crate::preview::RequestSender::deferred());
        v.sync_viewport_notice(cx);
        v.dock.as_ref().unwrap().properties.clone()
    });
    let field = "property-input-offscreen_opacity";
    super::properties::show(&h, field, cx);
    let origin = h.in_window(cx, |window, cx| {
        window.activate_window();
        let point = window
            .within(field)
            .find("slide-number-input")
            .bounds()
            .center();
        press(window, point, cx);
        point
    });
    let pos = |step: i32| origin - point(px((step * 12) as f32), px(0.));
    let notifications = Rc::new(Cell::new(0));
    let count = notifications.clone();
    let _subscription = cx.update(|cx| cx.observe(&h.view, move |_, _| count.set(count.get() + 1)));
    let mut last = 1.;
    for step in 1..=4 {
        h.in_window(cx, |w, cx| slide(w, pos(step), false, cx));
        cx.run_until_parked();
        h.view.update(cx, |v, cx| {
            let doc = v.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), history);
            let model = doc.skeletal_document();
            let offscreen = model.offscreen_for_part(&part.id).unwrap();
            let opacity = offscreen.keyforms[0].opacity;
            assert!(opacity < last && opacity > 0.);
            let shown = panel
                .read(cx)
                .field_input(schema::part::OPACITY.key)
                .read(cx)
                .value()
                .parse::<f32>()
                .unwrap();
            assert!((shown / 100. - opacity).abs() < 1e-5);
            let request = v
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .expect("offscreen frame");
            v.receive_viewport_frame(
                crate::preview::Frame {
                    binding: Some(request.binding),
                    trace_id: request.trace_id,
                    revision: request.revision,
                    canvas: request.canvas,
                    animation: None,
                    stats: (0, 0, 0),
                    image: Ok(crate::preview::test_image()),
                },
                cx,
            );
            let frame = &v
                .modeling_frame()
                .unwrap()
                .canvas
                .geometry
                .source
                .viewport_frame;
            assert_eq!(
                frame
                    .offscreens
                    .iter()
                    .find(|os| os.id == offscreen.id)
                    .unwrap()
                    .opacity,
                opacity
            );
            last = opacity;
        });
    }
    assert_eq!(notifications.get(), 0);
    h.in_window(cx, |w, cx| release(w, pos(4), cx));
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        press(w, origin, cx);
        slide(w, pos(2), false, cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        assert!(doc.has_pending_edit());
        assert_ne!(
            doc.skeletal_document()
                .offscreen_for_part(&part.id)
                .unwrap()
                .keyforms[0]
                .opacity,
            last
        );
        assert_eq!(doc.history_lengths().0, history.0 + 1);
    });
    h.in_window(cx, |w, cx| {
        w.press("escape", cx);
        release(w, pos(2), cx);
    });
    cx.run_until_parked();
    h.view.update(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        assert!(!doc.has_pending_edit());
        assert_eq!(
            doc.skeletal_document()
                .offscreen_for_part(&part.id)
                .unwrap()
                .keyforms[0]
                .opacity,
            last
        );
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(
            v.editor.document().unwrap().property_values(&part).unwrap()
                [&schema::part::OPACITY.key],
            zipzi_editor_core::PropertyValue::Float(1.)
        );
    });
}

#[gpui_kit::test]
fn slot_draw_order_scrub_updates_the_widget_and_presented_frame(cx: &mut TestAppContext) {
    use zipzi_editor_core::{Document, ObjectKind, ObjectRef};

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&path).unwrap();
    let model = doc.skeletal_document();
    let (slot, member) = model.rig().unwrap().slot_members().next().unwrap();
    assert_draw_order_scrub(
        cx,
        doc,
        tempfile::tempdir().unwrap(),
        ObjectRef::new(ObjectKind::Slot, &slot.id),
        member.target_id(),
    );
}

#[gpui_kit::test]
fn mesh_draw_order_scrub_updates_the_widget_and_presented_frame(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};

    let (mut doc, assets) = super::document_fixture::sample_document_with_two_layers().unwrap();
    let mesh = doc.skeletal_document().mesh_order()[0].clone();
    let target = ObjectRef::new(ObjectKind::Mesh, &mesh);
    doc.set_object_property(&target, schema::mesh::DRAW_ORDER.path, 0.into())
        .unwrap();
    assert_draw_order_scrub(cx, doc, assets, target, &mesh);
}

fn assert_draw_order_scrub(
    cx: &mut TestAppContext,
    mut doc: zipzi_editor_core::Document,
    assets: tempfile::TempDir,
    target: zipzi_editor_core::ObjectRef,
    mesh: &str,
) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{Document, EditorCommand, ObjectKind};

    let value = |doc: &Document| {
        let model = doc.skeletal_document();
        if target.kind == ObjectKind::Slot {
            model.slot(&target.id).unwrap().draw_order as f32
        } else {
            model.mesh(&target.id).unwrap().draw_order.unwrap()
        }
    };
    let field = if target.kind == ObjectKind::Slot {
        schema::SLOT_DRAW_ORDER.key
    } else {
        schema::mesh::DRAW_ORDER.key
    };
    let initial = value(&doc);
    let layout = doc.skeletal_document().evaluation_layout_id();
    let topology = doc.skeletal_document().canvas_topology_id();
    doc.navigate(target.clone()).unwrap();
    let history = doc.history_lengths();
    let h = setup_with_document(cx, doc, assets);
    let panel = h.view.update(cx, |view, cx| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        view.sync_viewport_notice(cx);
        view.dock.as_ref().unwrap().properties.clone()
    });
    super::properties::show(&h, "property-input-draw_order", cx);
    let origin = h.in_window(cx, |w, cx| {
        w.activate_window();
        let p = w
            .within("property-input-draw_order")
            .find("slide-number-input")
            .bounds()
            .center();
        press(w, p, cx);
        p
    });
    let pos = |step: i32| origin + point(px((step * 12) as f32), px(0.));
    let notifications = Rc::new(Cell::new(0));
    let count = notifications.clone();
    let _subscription = cx.update(|cx| cx.observe(&h.view, move |_, _| count.set(count.get() + 1)));
    let projections = panel.read_with(cx, |p, _| p.work_counts());
    let mut last = initial;
    for step in 1..=4 {
        h.in_window(cx, |w, cx| slide(w, pos(step), false, cx));
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            h.view.update(cx, |v, cx| {
                let doc = v.editor.document().unwrap();
                let order = value(doc);
                assert!(doc.has_pending_edit());
                assert!(order > last);
                assert_eq!(doc.history_lengths(), history);
                assert_eq!(doc.skeletal_document().canvas_topology_id(), topology);
                if target.kind == ObjectKind::Mesh {
                    assert_eq!(doc.skeletal_document().evaluation_layout_id(), layout);
                }
                let request = v
                    .presentation
                    .requests
                    .as_ref()
                    .unwrap()
                    .take_pending()
                    .expect("Draw Order preview");
                v.receive_viewport_frame_in(
                    crate::preview::Frame {
                        binding: Some(request.binding),
                        trace_id: request.trace_id,
                        revision: request.revision,
                        canvas: request.canvas,
                        animation: None,
                        stats: (0, 0, 0),
                        image: Ok(crate::preview::test_image()),
                    },
                    Some(w),
                    cx,
                );
                let frame = &v
                    .modeling_frame()
                    .unwrap()
                    .canvas
                    .geometry
                    .source
                    .viewport_frame;
                assert_eq!(
                    frame
                        .drawables
                        .iter()
                        .find(|d| d.id == mesh)
                        .unwrap()
                        .draw_order,
                    order.round() as i32
                );
                assert_eq!(
                    panel
                        .read(cx)
                        .field_input(field)
                        .read(cx)
                        .value()
                        .parse::<f32>()
                        .unwrap(),
                    order
                );
                last = order;
            });
            w.render_frame(cx);
        });
        cx.run_until_parked();
    }
    let after = panel.read_with(cx, |p, _| p.work_counts());
    assert_eq!((projections.0, projections.1), (after.0, after.1));
    assert_eq!(notifications.get(), 0);
    h.in_window(cx, |w, cx| release(w, pos(4), cx));
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert!(!doc.has_pending_edit());
        assert_eq!(doc.history_lengths().0, history.0 + 1);
        assert_eq!(value(doc), last);
    });
    h.in_window(cx, |w, cx| {
        press(w, origin, cx);
        slide(w, pos(3), false, cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert!(doc.has_pending_edit());
        assert_ne!(value(doc), last);
    });
    h.in_window(cx, |w, cx| {
        w.press("escape", cx);
        release(w, pos(3), cx);
    });
    cx.run_until_parked();
    h.view.update(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        assert!(!doc.has_pending_edit());
        assert_eq!(value(doc), last);
        assert_eq!(doc.history_lengths().0, history.0 + 1);
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(value(v.editor.document().unwrap()), initial);
    });
}

#[gpui_kit::test]
fn newer_canvas_pose_is_not_replaced_by_a_late_worker_frame(cx: &mut TestAppContext) {
    use zipzi_editor_core::EditorCommand;
    let (document, assets) = super::document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let h = setup_with_document(cx, document, assets);
    h.view.update(cx, |view, _| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
    });
    let mut frames = Vec::new();
    for value in [0.25, 0.75] {
        h.view.update(cx, |view, cx| {
            let result = view.editor.execute(EditorCommand::SetPreviewParameter {
                parameter_id: parameter.clone(),
                value,
            });
            view.complete_preview_edit(result, cx);
            let request = view
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .unwrap();
            frames.push(crate::preview::Frame {
                binding: Some(request.binding),
                trace_id: request.trace_id,
                revision: request.revision,
                canvas: request.canvas,
                animation: None,
                stats: (0, 0, 0),
                image: Ok(crate::preview::test_image()),
            });
        });
    }
    let latest = frames.pop().unwrap();
    let version = latest.canvas.as_ref().unwrap().version;
    h.view.update(cx, |view, cx| {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let viewport = latest.binding.unwrap().viewport;
            let (sender, receiver) = crate::worker_queue::mailbox();
            view.presentation.ready_previews = Some(receiver.drain_handle());
            sender.send(Some(viewport), latest).unwrap();
            let frame = view.take_ready_preview(viewport).unwrap();
            view.latch_ready_preview(frame, None, cx);
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        view.receive_viewport_frame(latest, cx);
        view.receive_viewport_frame(frames.pop().unwrap(), cx);
        assert_eq!(view.modeling_frame().unwrap().canvas.version, version);
        assert!(std::sync::Arc::ptr_eq(
            &view
                .modeling_frame()
                .unwrap()
                .canvas
                .geometry
                .source
                .viewport_frame,
            &view.editor.evaluated_frame().unwrap()
        ));
    });
}

#[gpui_kit::test]
fn parameter_previews_refresh_the_canvas_only_when_the_new_frame_arrives(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::EditorCommand;
    let (document, assets) = super::document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let h = setup_with_document(cx, document, assets);
    let canvas = h.view.read_with(cx, |view, _| {
        view.dock.as_ref().unwrap().active_viewport().clone()
    });
    h.view.update(cx, |view, cx| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        view.sync_viewport_notice(cx);
    });
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    let _observe =
        cx.update(|cx| cx.observe(&canvas, move |_, _| observed.set(observed.get() + 1)));
    let mut last_revision = None;
    for value in [0.25, 0.5, 0.75] {
        h.view.update(cx, |view, cx| {
            let result = view.editor.execute(EditorCommand::SetPreviewParameter {
                parameter_id: parameter.clone(),
                value,
            });
            view.complete_preview_edit(result, cx);
        });
        cx.run_until_parked();
        assert_eq!(notifications.get(), 0, "input refreshed the old canvas");
        let request = h.view.read_with(cx, |view, _| {
            view.presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .unwrap()
        });
        assert_ne!(last_revision, Some(request.revision));
        last_revision = Some(request.revision);
        let expected_version = request.canvas.as_ref().unwrap().version;
        h.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.document().unwrap().parameters()[0].value, value);
        });

        let image = crate::preview::test_image();
        h.view.update(cx, |view, cx| {
            view.receive_viewport_frame(
                crate::preview::Frame {
                    binding: Some(request.binding),
                    trace_id: request.trace_id,
                    revision: request.revision,
                    canvas: request.canvas,
                    animation: None,
                    stats: (0, 0, 0),
                    image: Ok(image),
                },
                cx,
            )
        });
        cx.run_until_parked();
        assert_eq!(
            notifications.get(),
            1,
            "new canvas was not refreshed exactly once"
        );
        h.view.read_with(cx, |view, _| {
            assert_eq!(
                view.modeling_frame().unwrap().canvas.version,
                expected_version
            );
        });
        notifications.set(0);
    }
    // A missing worker must still refresh and expose the preview error.
    h.view.update(cx, |view, cx| {
        view.presentation.requests = None;
        let result = view.editor.execute(EditorCommand::SetPreviewParameter {
            parameter_id: parameter,
            value: 0.,
        });
        view.complete_preview_edit(result, cx);
    });
    cx.run_until_parked();
    assert!(notifications.get() > 0);
    h.view.read_with(cx, |view, _| {
        assert!(
            view.presentation.viewport_frames[&view.presentation.viewport_slots[0]]
                .error
                .is_some()
        )
    });
}

#[gpui_kit::test]
fn timeline_channel_scrubs_reuse_overview_and_do_not_notify_the_editor_owner(
    cx: &mut TestAppContext,
) {
    use super::{
        document_fixture,
        slide_number_input::{press, release, slide},
    };
    use gpui_kit::{point, px};
    use std::{cell::Cell, rc::Rc};
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_with_document(cx, document, assets);
    let (timeline, origin, key) = harness.in_window(cx, |window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        harness.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor
                .set_animation_preview_mode(doc, zipzi_editor_core::AnimationPreviewMode::Editing)
                .unwrap();
            v.redraw(cx);
        });
        window.render_frame(cx);
        let projection = harness.editor(cx).timeline_projection().unwrap();
        let row = projection
            .rows
            .iter()
            .find(|row| row.track_id.is_some() && !row.keys.is_empty())
            .unwrap();
        let origin = window
            .within("timeline-rows")
            .find(format!("timeline-number-RowValue({:?})", row.id))
            .bounds()
            .center();
        let timeline = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .clone();
        press(window, origin, cx);
        (timeline, origin, row.keys[0].clone())
    });
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    let _observe =
        cx.update(|cx| cx.observe(&harness.view, move |_, _| observed.set(observed.get() + 1)));
    let status_bar = harness
        .view
        .read_with(cx, |view, _| view.feedback.bar.clone());
    let before = timeline.read_with(cx, |timeline, _| {
        (
            timeline.renders(),
            timeline.scene_builds(),
            timeline.scene_paints(),
        )
    });
    let status_renders_before = status_bar.read_with(cx, |bar, _| bar.renders());
    for sample in 1..=12 {
        harness.in_window(cx, |window, cx| {
            slide(
                window,
                origin + point(px(sample as f32 * 8.), px(0.)),
                false,
                cx,
            );
        });
        harness.in_window(cx, |window, cx| window.draw(cx).clear(cx));
    }
    let after = timeline.read_with(cx, |timeline, _| {
        (
            timeline.renders(),
            timeline.scene_builds(),
            timeline.scene_paints(),
        )
    });
    let status_renders_after = status_bar.read_with(cx, |bar, _| bar.renders());
    assert_eq!(
        notifications.get(),
        0,
        "candidate updates notified unrelated editor views"
    );
    assert!(
        status_renders_after - status_renders_before <= 1,
        "StatusBar rendered {} times during 12 scrub samples",
        status_renders_after - status_renders_before
    );
    assert!(
        after.0 - before.0 <= 13,
        "{} Timeline renders for 12 moves",
        after.0 - before.0
    );
    assert_eq!(
        after.1, before.1,
        "value-only edits rebuilt the overview scene"
    );
    assert!(
        after.2 - before.2 <= 1,
        "static overview was repainted repeatedly"
    );
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.timeline_edit().unwrap().identity.revision, 12);
        assert!(
            (view
                .editor
                .timeline_projection()
                .unwrap()
                .key(&key)
                .unwrap()
                .value
                - 0.24)
                .abs()
                < 0.00001
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
    });
    harness.in_window(cx, |window, cx| {
        window.press("escape", cx);
        release(window, origin, cx);
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert!(view.editor.timeline_edit().is_none());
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

/// New preview frames must not trigger a second frame just to repaint an
/// unchanged zoom readout in the separately observed dock header.
#[gpui_kit::test]
fn canvas_frame_notifications_do_not_redraw_unchanged_header(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let canvas = harness.view.read_with(cx, |view, _| {
        view.dock.as_ref().unwrap().active_viewport().clone()
    });
    for _ in 0..3 {
        canvas.update(cx, |_, cx| cx.notify());
        harness.in_window(cx, |window, cx| {
            window.draw(cx).clear(cx);
        });
    }
    harness.in_window(cx, |window, _| window.reset_layout_stats());
    for _ in 0..10 {
        harness.in_window(cx, |window, cx| {
            canvas.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
    }
    let frames = harness.in_window(cx, |window, _| window.layout_stats().frames);
    assert_eq!(
        frames, 10,
        "unchanged canvas header scheduled redundant draws"
    );
}

#[gpui_kit::test]
fn canvas_prepaint_writes_layout_only_when_bounds_or_metrics_change(cx: &mut TestAppContext) {
    use gpui_kit::{App, px, size};
    let harness = setup(cx);
    let canvas = harness.view.read_with(cx, |view, _| {
        view.dock.as_ref().unwrap().active_viewport().clone()
    });
    let viewport = canvas.read_with(cx, |surface, _| surface.viewport);
    let draw = |cx: &mut TestAppContext| {
        harness.in_window(cx, |window, cx| {
            App::notify(cx, canvas.entity_id());
            window.draw(cx).clear(cx);
        });
    };
    for _ in 0..3 {
        draw(cx);
    }
    let syncs = canvas.read_with(cx, |surface, _| surface.layout_syncs);
    assert!(syncs > 0, "initial layout was never synchronized");
    for _ in 0..10 {
        draw(cx);
    }
    assert_eq!(
        canvas.read_with(cx, |surface, _| surface.layout_syncs),
        syncs,
        "unchanged canvas prepaint wrote retained entity dependencies"
    );

    let before = harness.view.read_with(cx, |view, _| {
        view.editor.viewport_metrics(viewport).unwrap()
    });
    cx.simulate_window_resize(harness.window, size(px(1200.), px(800.)));
    draw(cx);
    let resized = harness.view.read_with(cx, |view, _| {
        view.editor.viewport_metrics(viewport).unwrap()
    });
    let bounds = canvas.read_with(cx, |surface, _| surface.benchmark_bounds().unwrap());
    assert_ne!(
        (before.width, before.height),
        (resized.width, resized.height)
    );
    assert_eq!(resized.width, bounds.size.width.as_f32());
    assert_eq!(resized.height, bounds.size.height.as_f32());

    cx.simulate_window_scale_factor_change(harness.window, 2.);
    draw(cx);
    let scaled = harness.view.read_with(cx, |view, _| {
        view.editor.viewport_metrics(viewport).unwrap()
    });
    assert_eq!(scaled.scale_factor, 2.);
    assert_eq!(
        (scaled.width, scaled.height),
        (resized.width, resized.height)
    );

    // Hiding/rebinding can clear core metrics without changing the last UI bounds.
    harness.view.update(cx, |view, _| {
        view.editor
            .set_viewport_metrics(viewport, Default::default());
    });
    draw(cx);
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.viewport_metrics(viewport), Some(scaled));
    });
    let settled = canvas.read_with(cx, |surface, _| surface.layout_syncs);
    assert!(
        settled >= syncs + 3,
        "resize, DPI and restored metrics were not synchronized"
    );
    for _ in 0..3 {
        draw(cx);
    }
    assert_eq!(
        canvas.read_with(cx, |surface, _| surface.layout_syncs),
        settled
    );
}

#[gpui_kit::test]
fn dense_document_properties_virtualize_and_remain_scrollable_after_resize(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::dock::DockPlacement;
    use gpui_kit::*;
    use zipzi_core::{Canvas, Vec2, document::CdiParameterGroup};
    let assets = tempfile::tempdir().unwrap();
    let mut session = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        Canvas::new(256., 256., Vec2::default(), 1.),
    )
    .unwrap();
    crate::test_fixture::publish_fixture(&mut session, "Dense property fixture", |edit| {
        for i in 0..200 {
            edit.edit_organization(zipzi_sdk::OrganizationEdit::CreateGroup {
                group: CdiParameterGroup {
                    id: uuid::Uuid::from_u128(i + 1).to_string(),
                    name: format!("Group {i}"),
                    runtime_id: format!("Group{i}"),
                    parent_id: None,
                    extensions: Default::default(),
                },
                before: None,
            })?;
        }
        Ok(())
    })
    .unwrap();
    let saved = crate::test_fixture::save_fixture(&mut session, &assets.path().join("dense.zipzi"))
        .unwrap();
    let document = zipzi_editor_core::Document::open(&saved.path).unwrap();
    let view = document.view();
    let object = &view.object_index().objects[0].reference;
    let fields: Vec<_> =
        crate::panels::document_panel::property_rows(&view.object_details_json(object).unwrap())
            .into_iter()
            .filter(|(field, _)| {
                !field.starts_with("export_settings.") && !field.starts_with("source_canvas.")
            })
            .collect();
    assert!(fields.len() > 500);
    let first_detail: SharedString =
        format!("object-property-{}", fields.first().unwrap().0).into();
    let last: SharedString = format!("object-property-{}", fields.last().unwrap().0).into();
    let harness = setup_with_document(cx, document, assets);
    let properties = harness
        .view
        .read_with(cx, |view, _| view.dock.as_ref().unwrap().properties.clone());
    harness.in_window(cx, |window, cx| {
        window.click("property-group-$details", cx);
        window.render_frame(cx);
    });
    for width in [280., 180., 340.] {
        harness.in_window(cx, |window, cx| {
            let builds = properties.read(cx).row_builds();
            let cache = properties.read(cx).properties_cache_stats();
            let projection_builds = properties.read(cx).work_counts().0;
            let area = harness.view.read(cx).dock.as_ref().unwrap().area.clone();
            area.update(cx, |area, cx| {
                area.set_dock_size(DockPlacement::Right, px(width), window, cx)
            });
            window.render_frame(cx);
            // Count construction across every intermediate draw, not just the
            // elements left in the final frame. Allow overscan and remeasurement.
            let built = properties.read(cx).row_builds() - builds;
            assert_eq!(
                properties.read(cx).work_counts().0,
                projection_builds,
                "resize must reuse the complete row projection"
            );
            assert_eq!(
                properties.read(cx).properties_cache_stats(),
                cache,
                "resize must reuse property data"
            );
            assert!(
                built > 0 && built < 120,
                "resize built {built} rows at width {width}"
            );
            let visible = fields
                .iter()
                .filter(|(field, _)| {
                    window
                        .try_find(format!("object-property-{field}"))
                        .is_some()
                })
                .count();
            assert!(
                visible > 0 && visible < 40,
                "laid out {visible} properties at width {width}"
            );
            for _ in 0..3 {
                window.scroll(
                    "object-properties",
                    ScrollDelta::Pixels(point(px(0.), px(-100_000.))),
                    cx,
                );
                window.render_frame(cx);
            }
            let viewport = window.find("object-properties").bounds();
            let end = window.find(last.clone()).bounds();
            assert!(end.top() >= viewport.top() && end.bottom() <= viewport.bottom() + px(1.));
            window.scroll(
                "object-properties",
                ScrollDelta::Pixels(point(px(0.), px(100_000.))),
                cx,
            );
            window.render_frame(cx);
            assert!(
                window
                    .try_find("object-property-export_settings.padding_pixels")
                    .is_none()
            );
            window.click("property-group-$details", cx);
            window.render_frame(cx);
            assert!(
                window
                    .try_find("object-property-export_settings.padding_pixels")
                    .is_none()
            );
            assert!(window.try_find(first_detail.clone()).is_none());
            window.click("property-group-$details", cx);
            window.render_frame(cx);
            assert!(window.try_find(first_detail.clone()).is_some());
        });
    }
}

#[gpui_kit::test]
fn property_choices_and_rows_survive_redraws_and_refresh_after_history(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px, size};
    use zipzi_editor_core::{
        Document, EditorCommand, ObjectKind, ObjectRef, ParameterDraft, ParameterGroupDraft,
    };

    let mut doc = Document::new_blank().unwrap();
    let group = doc
        .create_parameter_group(
            ParameterGroupDraft {
                name: "Face".into(),
                runtime_id: "Face".into(),
                parent_id: None,
            },
            doc.parameter_model_revision(),
        )
        .unwrap();
    let parameter = doc.create_parameter(ParameterDraft::default()).unwrap();
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    cx.simulate_window_resize(h.window, size(px(1100.), px(1400.)));
    let panel = h
        .view
        .read_with(cx, |view, _| view.dock.as_ref().unwrap().properties.clone());
    h.in_window(cx, |window, cx| {
        window.activate_window();
        window.render_frame(cx);
        assert!(window.try_find("property-select-group_id").is_some());
        assert!(
            panel
                .read(cx)
                .choice_labels(schema::parameter::GROUP_ID.key)
                .contains(&"Face".into())
        );
    });
    cx.run_until_parked();
    let before = panel.read_with(cx, |p, _| p.work_counts());
    let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&panel, move |_, _| observed.set(observed.get() + 1)));
    for _ in 0..5 {
        h.view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        h.in_window(cx, |window, cx| window.render_frame(cx));
    }
    assert_eq!(
        notifications.get(),
        0,
        "unrelated owner notifications must not notify the inspector again"
    );
    let after = panel.read_with(cx, |p, _| p.work_counts());
    assert_eq!((after.0, after.1), (before.0, before.1));
    for _ in 0..5 {
        panel.update(cx, |_, cx| cx.notify());
        h.in_window(cx, |window, cx| window.render_frame(cx));
    }
    let after = panel.read_with(cx, |p, _| p.work_counts());
    assert!(after.2 > before.2);
    assert_eq!((after.0, after.1), (before.0, before.1));

    let origin = h.in_window(cx, |window, cx| {
        let origin = window
            .within("property-input-default_value")
            .find("slide-number-input")
            .bounds()
            .center();
        press(window, origin, cx);
        origin
    });
    for sample in 1..=8 {
        h.in_window(cx, |window, cx| {
            slide(
                window,
                origin + point(px(sample as f32 * 8.), px(0.)),
                false,
                cx,
            );
            window.render_frame(cx);
        });
    }
    let after = panel.read_with(cx, |p, _| p.work_counts());
    assert_eq!(
        (after.0, after.1),
        (before.0, before.1),
        "candidate values must reuse choices and collapsed rows"
    );
    h.view.read_with(cx, |view, _| {
        assert!(
            view.editor
                .document()
                .unwrap()
                .object_details_json(&ObjectRef::new(ObjectKind::Parameter, &parameter))
                .unwrap()["default_value"]
                .as_f64()
                .unwrap()
                > 0.
        );
    });
    h.in_window(cx, |window, cx| {
        window.press("escape", cx);
        release(window, origin, cx);
        window.render_frame(cx);
    });
    h.view.update(cx, |view, cx| {
        view.editor
            .execute(EditorCommand::SetObjectProperty {
                object: ObjectRef::new(ObjectKind::ParameterGroup, &group),
                field: "name".into(),
                value: serde_json::json!("Eyes"),
            })
            .unwrap();
        view.editor
            .execute(EditorCommand::Navigate(ObjectRef::new(
                ObjectKind::Parameter,
                &parameter,
            )))
            .unwrap();
        view.redraw(cx);
    });
    h.in_window(cx, |window, cx| window.render_frame(cx));
    assert!(
        panel
            .read_with(cx, |p, _| p.choice_labels(schema::parameter::GROUP_ID.key))
            .contains(&"Eyes".into())
    );
    h.view.update(cx, |view, cx| {
        view.editor.execute(EditorCommand::Undo).unwrap();
        view.editor
            .execute(EditorCommand::Navigate(ObjectRef::new(
                ObjectKind::Parameter,
                &parameter,
            )))
            .unwrap();
        view.redraw(cx);
    });
    h.in_window(cx, |window, cx| window.render_frame(cx));
    let labels = panel.read_with(cx, |p, _| p.choice_labels(schema::parameter::GROUP_ID.key));
    assert!(labels.contains(&"Face".into()));
    assert!(!labels.contains(&"Eyes".into()));
}

fn physics_properties_harness(cx: &mut TestAppContext) -> super::Harness {
    use gpui_kit::{px, size};
    use zipzi_editor_core::CommandId;

    let (document, assets) = super::document_fixture::combined_animation_document().unwrap();
    let h = setup_with_document(cx, document, assets);
    cx.update(|cx| cx.set_reduce_motion(true));
    h.in_window(cx, |window, cx| {
        window.resize(size(px(1100.), px(1400.)));
        window.activate_window();
        h.view.update(cx, |view, cx| {
            view.run_command(CommandId::AnimationWorkspace, window, cx);
            view.dock.as_ref().unwrap().show_assets(
                zipzi_editor_core::AssetKind::Physics,
                window,
                cx,
            );
        });
        window.render_frame(cx);
        window.click(("physics-group-row", 0usize), cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    h
}

#[gpui_kit::test]
fn physics_resource_commits_reuse_controls_but_keep_revision_and_structure_guards(
    cx: &mut TestAppContext,
) {
    use crate::properties::physics::NumberField;
    use zipzi_editor_core::{EditorCommand, PropertyPatch, PropertyScope, PropertyValue};

    let h = physics_properties_harness(cx);
    let panel = h
        .view
        .read_with(cx, |v, _| v.dock.as_ref().unwrap().properties.clone());
    let key = h.view.read_with(cx, |v, _| {
        NumberField::InputWeight(0)
            .spec(
                &v.editor
                    .document()
                    .unwrap()
                    .physics_definition()
                    .unwrap()
                    .data
                    .settings[0],
            )
            .key
    });
    let (name, weight, initial) = panel.read_with(cx, |p, _| {
        (
            p.field_input(schema::physics::NAME.key),
            p.field_input(key),
            p.current_target().unwrap().clone(),
        )
    });
    let mut stale_form = crate::properties::form::PropertyForm::default();
    h.view.read_with(cx, |v, _| {
        stale_form.sync_definition(
            initial.definition(&v.editor),
            initial.values(&v.editor).unwrap(),
        )
    });
    stale_form.edit(&schema::physics::NAME, "Stale name".into());
    let stale_patch = PropertyPatch {
        scope: initial.scope.clone(),
        ..stale_form
            .patch(initial.object.kind, schema::physics::NAME.key)
            .unwrap()
    };

    for (index, value) in [25., 75., 35.].into_iter().enumerate() {
        h.in_window(cx, |window, cx| {
            window
                .within("physics-number-InputWeight(0)")
                .click("slide-number-input", cx);
            window.press("cmd-a", cx);
            window.input(&value.to_string(), cx);
            window.press("enter", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        h.view.read_with(cx, |v, cx| {
            assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
            let doc = v.editor.document().unwrap();
            assert_eq!(
                doc.physics_definition().unwrap().data.settings[0].inputs[0].weight,
                value
            );
            assert_eq!(doc.history_lengths(), (index + 1, 0));
            let p = panel.read(cx);
            assert_eq!(p.field_input(schema::physics::NAME.key), name);
            assert_eq!(p.field_input(key), weight);
            assert_eq!(weight.read(cx).value(), value.to_string());
            assert_eq!(
                p.current_target().unwrap().scope,
                PropertyScope::Resource {
                    revision: doc.model_generation()
                }
            );
            assert_ne!(p.current_target().unwrap(), &initial);
        });
    }
    h.view.update(cx, |v, _| {
        assert!(
            initial.commit(&mut v.editor, stale_patch).is_err(),
            "widget reuse must not revive a captured resource revision"
        );
        assert_eq!(v.editor.document().unwrap().history_lengths(), (3, 0));
    });
    for (command, value) in [(EditorCommand::Undo, 75.), (EditorCommand::Redo, 35.)] {
        h.in_window(cx, |window, cx| {
            h.view.update(cx, |v, cx| {
                v.editor.execute(command).unwrap();
                v.redraw(cx);
            });
            window.render_frame(cx);
        });
        cx.run_until_parked();
        panel.read_with(cx, |p, cx| {
            assert_eq!(p.field_input(key), weight);
            assert_eq!(weight.read(cx).value(), value.to_string());
            assert_eq!(
                p.current_target()
                    .unwrap()
                    .values(&h.view.read(cx).editor)
                    .unwrap()[&key],
                PropertyValue::Float(value)
            );
        });
    }
    h.in_window(cx, |window, cx| {
        window.click("physics-channel-false-0", cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    let after_structure = panel.read_with(cx, |p, _| {
        assert_ne!(
            p.field_input(key),
            weight,
            "new fields must invalidate the cached controls"
        );
        let input = p.field_input(schema::physics::NAME.key);
        assert_ne!(input, name);
        input
    });
    // The Physics resource list owns copy through its current context menu.
    h.in_window(cx, |window, cx| {
        window.click_with_options(
            ("physics-group-row", 0usize),
            gpui_kit::test::ClickOptions::new().with_button(gpui_kit::MouseButton::Right),
            cx,
        );
    });
    cx.run_until_parked();
    h.in_window(cx, |window, cx| {
        let duplicate = (0..16usize)
            .find(|index| {
                window
                    .within("popup-menu")
                    .try_find(*index)
                    .is_some_and(|item| item.label() == Some("Duplicate"))
            })
            .expect("Physics Duplicate command");
        window.within("popup-menu").click(duplicate, cx);
    });
    cx.run_until_parked();
    // Duplicating a physics group asks for confirmation before pasting.
    assert!(cx.has_pending_prompt());
    panel.read_with(cx, |p, _| {
        assert_eq!(p.current_target().unwrap().object, initial.object);
    });
    cx.simulate_prompt_answer("Continue Paste");
    cx.run_until_parked();
    h.in_window(cx, |window, cx| window.render_frame(cx));
    panel.read_with(cx, |p, _| {
        assert_ne!(p.current_target().unwrap().object, initial.object);
        assert_ne!(p.field_input(schema::physics::NAME.key), after_structure);
    });
}

#[gpui_kit::test]
fn physics_resource_revision_refresh_discards_unsubmitted_widget_text(cx: &mut TestAppContext) {
    use zipzi_editor_core::{PropertyPatch, PropertyValue};

    let h = physics_properties_harness(cx);
    let panel = h
        .view
        .read_with(cx, |v, _| v.dock.as_ref().unwrap().properties.clone());
    let input = panel.read_with(cx, |p, _| p.field_input(schema::physics::NAME.key));
    let target = panel.read_with(cx, |p, _| p.current_target().unwrap().clone());
    let patch = h.view.read_with(cx, |v, _| PropertyPatch {
        scope: target.scope.clone(),
        expected: [(
            schema::physics::NAME.key,
            target.values(&v.editor).unwrap()[&schema::physics::NAME.key].clone(),
        )]
        .into(),
        changes: [(
            schema::physics::NAME.key,
            PropertyValue::Text("External name".into()),
        )]
        .into(),
    });
    h.in_window(cx, |window, cx| {
        input.update(cx, |input, cx| {
            // No Change event: this draft has not reached the form yet.
            input.set_value("Unsubmitted draft", window, cx);
            input.focus(window, cx);
        });
        h.view.update(cx, |v, cx| {
            target.commit(&mut v.editor, patch).unwrap();
            v.redraw(cx);
        });
        window.render_frame(cx);
        assert_eq!(panel.read(cx).field_input(schema::physics::NAME.key), input);
        assert_eq!(input.read(cx).value(), "External name");
        window.press("enter", cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        assert_eq!(doc.history_lengths(), (1, 0));
        assert_eq!(
            doc.property_values(&target.object).unwrap()[&schema::physics::NAME.key].text(),
            "External name"
        );
        assert!(
            !v.authoring
                .property_forms
                .dirty_document(v.editor.active_id().unwrap())
        );
    });
}

#[gpui_kit::test]
fn motion_select_keeps_static_properties_retained_during_canvas_frames(cx: &mut TestAppContext) {
    use gpui_kit::{px, size};

    let (document, assets) = super::document_fixture::animation_document().unwrap();
    let h = setup_with_document(cx, document, assets);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (panel, canvas) = h.in_window(cx, |window, cx| {
        window.activate_window();
        window.resize(size(px(1440.), px(1200.)));
        window.render_frame(cx);
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        window.blur(cx);
        let dock = h.view.read(cx).dock.as_ref().unwrap();
        (dock.properties.clone(), dock.active_viewport().clone())
    });
    cx.run_until_parked();
    h.in_window(cx, |window, cx| {
        // Settle initial selection and its changed searchable configuration.
        for _ in 0..3 {
            window.draw(cx).clear(cx);
        }
        let target = panel.read(cx).current_target().unwrap().clone();
        let sound = target
            .definition(&h.view.read(cx).editor)
            .fields
            .into_iter()
            .find(|f| f.binding.key.name() == "registration_sound")
            .unwrap();
        assert!(
            window
                .try_find(format!("property-select-{}", sound.binding.key.identity()))
                .is_some()
        );
        window.reset_layout_stats();
    });
    let before = panel.read_with(cx, |p, _| p.work_counts());
    let name = panel.read_with(cx, |p, cx| {
        p.field_input(schema::motion::NAME.key).read(cx).value()
    });
    for _ in 0..12 {
        h.in_window(cx, |window, cx| {
            canvas.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
    }
    let after = panel.read_with(cx, |p, cx| {
        assert_eq!(
            p.field_input(schema::motion::NAME.key).read(cx).value(),
            name
        );
        p.work_counts()
    });
    assert_eq!(
        after, before,
        "unchanged Select configuration invalidated the properties subtree"
    );
    h.in_window(cx, |window, _| assert_eq!(window.layout_stats().frames, 12));
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (0, 0))
    });
}

#[gpui_kit::test]
fn physics_resource_refresh_reuses_closed_selects_but_invalidates_open_choices(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{PropertyPatch, PropertyValue};

    let h = physics_properties_harness(cx);
    let panel = h
        .view
        .read_with(cx, |v, _| v.dock.as_ref().unwrap().properties.clone());
    let key = panel.read_with(cx, |p, cx| {
        p.current_target()
            .unwrap()
            .definition(&h.view.read(cx).editor)
            .fields
            .into_iter()
            .find(|f| f.binding.key.name() == "input_axis")
            .unwrap()
            .binding
            .key
    });
    let original = panel.read_with(cx, |p, _| p.field_select(key));
    for open in [false, true] {
        h.in_window(cx, |window, cx| {
            if open {
                window
                    .within(format!("property-select-{}", key.identity()))
                    .click("input", cx);
                assert!(original.read(cx).is_open());
            }
            let target = panel.read(cx).current_target().unwrap().clone();
            h.view.update(cx, |v, cx| {
                let patch = PropertyPatch {
                    scope: target.scope.clone(),
                    expected: [(
                        schema::physics::NAME.key,
                        target.values(&v.editor).unwrap()[&schema::physics::NAME.key].clone(),
                    )]
                    .into(),
                    changes: [(
                        schema::physics::NAME.key,
                        PropertyValue::Text(format!("External {open}")),
                    )]
                    .into(),
                };
                target.commit(&mut v.editor, patch).unwrap();
                v.redraw(cx);
            });
            window.render_frame(cx);
        });
        cx.run_until_parked();
        panel.read_with(cx, |p, cx| {
            let current = p.field_select(key);
            assert_eq!(current == original, !open);
            assert!(!current.read(cx).is_open());
        });
    }
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (2, 0))
    });
}

#[gpui_kit::test]
fn list_searchable_only_notifies_when_the_value_changes(cx: &mut TestAppContext) {
    use gpui_kit::component::{
        IndexPath,
        list::{ListDelegate, ListItem, ListState},
    };
    use gpui_kit::{Context, Window};
    use std::{cell::Cell, rc::Rc};

    struct Items;
    impl ListDelegate for Items {
        type Item = ListItem;
        fn items_count(&self, _: usize, _: &gpui_kit::App) -> usize {
            1
        }
        fn set_selected_index(
            &mut self,
            _: Option<IndexPath>,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) {
        }
        fn render_item(
            &mut self,
            index: IndexPath,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) -> Option<ListItem> {
            Some(ListItem::new(index.row))
        }
    }
    let h = setup(cx);
    let list = h.in_window(cx, |window, cx| {
        cx.new(|cx| ListState::new(Items, window, cx))
    });
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&list, move |_, _| observed.set(observed.get() + 1)));
    for (searchable, expected) in [(false, 0), (true, 1), (true, 1), (false, 2), (false, 2)] {
        h.in_window(cx, |_, cx| {
            list.update(cx, |list, cx| list.set_searchable(searchable, cx))
        });
        cx.run_until_parked();
        assert_eq!(notifications.get(), expected);
    }
}

#[gpui_kit::test]
fn parameter_number_changes_request_distinct_poses_without_editor_notifications(
    cx: &mut TestAppContext,
) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    let (document, assets) = super::document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let history = document.history_lengths();
    let h = setup_with_document(cx, document, assets);
    h.view.update(cx, |view, _| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        view.feedback.error = None;
        view.feedback.message.clear();
        view.feedback.transient = None;
        for frame in view.presentation.viewport_frames.values_mut() {
            frame.error = None;
        }
    });
    let origin = h.in_window(cx, |window, cx| {
        window.activate_window();
        window.draw(cx).clear(cx);
        let origin = window
            .find(format!("parameter-value-{parameter}"))
            .bounds()
            .center();
        press(window, origin, cx);
        origin
    });
    for _ in 0..3 {
        h.in_window(cx, |window, cx| window.draw(cx).clear(cx));
    }
    use std::{cell::Cell, rc::Rc};
    let notifications = Rc::new(Cell::new(0));
    let seen = notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    let mut previous = None;
    for sample in 1..=12 {
        h.in_window(cx, |window, cx| {
            slide(
                window,
                origin + point(px(8. + sample as f32), px(0.)),
                false,
                cx,
            );
        });
        cx.run_until_parked();
        h.view.update(cx, |view, cx| {
            let request = view
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .expect("number did not request a pose");
            assert_ne!(previous, Some(request.revision));
            previous = Some(request.revision);
            assert_eq!(view.editor.document().unwrap().history_lengths(), history);
            view.receive_viewport_frame(
                crate::preview::Frame {
                    binding: Some(request.binding),
                    trace_id: request.trace_id,
                    revision: request.revision,
                    canvas: request.canvas,
                    animation: None,
                    stats: (0, 0, 0),
                    image: Ok(crate::preview::test_image()),
                },
                cx,
            );
        });
        cx.run_until_parked();
        h.in_window(cx, |window, cx| {
            window.draw(cx).clear(cx);
            let row = window.within(format!("parameter-value-{parameter}"));
            let surface = row.find("slide-number-surface");
            let text = surface.value().unwrap();
            assert_eq!(text.split_once('.').unwrap().1.len(), 1, "{text}");
            assert_eq!(surface.bounds().center(), origin);
        });
    }
    assert_eq!(
        notifications.get(),
        0,
        "preview input notified the editor owner"
    );
    h.view.read_with(cx, |v, _| {
        assert!(v.editor.document().unwrap().parameters()[0].value > 0.)
    });
    h.in_window(cx, |window, cx| release(window, origin, cx));
}

#[gpui_kit::test]
fn transient_feedback_only_notifies_the_status_bar(cx: &mut TestAppContext) {
    let h = setup(cx);
    h.view.update(cx, |v, _| {
        v.presentation.requests = Some(crate::preview::RequestSender::deferred());
        v.feedback.error = None;
        v.feedback.message.clear();
        v.feedback.transient = None;
        for frame in v.presentation.viewport_frames.values_mut() {
            frame.error = None;
        }
    });
    for _ in 0..3 {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| w.draw(cx).clear(cx));
    }
    h.in_window(cx, |w, cx| w.draw(cx).clear(cx));
    use std::{cell::Cell, rc::Rc};
    let notifications = Rc::new(Cell::new(0));
    let seen = notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    for message in ["first notice", "updated notice"] {
        h.view.update(cx, |v, cx| v.set_status_message(message, cx));
        cx.run_until_parked();
        h.in_window(cx, |w, cx| w.draw(cx).clear(cx));
        h.view.read_with(cx, |v, cx| {
            assert_eq!(
                v.feedback.bar.read(cx).displayed_message(),
                Some((message, false))
            );
        });
    }
    h.view
        .update(cx, |v, cx| v.clear_status_message("updated notice", cx));
    cx.run_until_parked();
    h.in_window(cx, |w, cx| w.draw(cx).clear(cx));
    assert_eq!(notifications.get(), 0, "feedback notified the editor owner");
}

#[gpui_kit::test]
fn draw_order_keyboard_preview_crosses_neighbor_and_commits_or_cancels(cx: &mut TestAppContext) {
    use gpui_kit::{Focusable, InputEvent, KeyDownEvent, KeyUpEvent, Keystroke};
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};
    let (mut doc, assets) = super::document_fixture::sample_document_with_two_layers().unwrap();
    let ids = doc.skeletal_document().mesh_order().to_vec();
    let selected = ObjectRef::new(ObjectKind::Mesh, &ids[0]);
    for (id, value) in ids.iter().zip([0, 100]) {
        doc.set_object_property(
            &ObjectRef::new(ObjectKind::Mesh, id),
            "draw_order",
            value.into(),
        )
        .unwrap();
    }
    doc.select_object(selected.clone()).unwrap();
    let history = doc.history_lengths();
    let h = setup_with_document(cx, doc, assets);
    let panel = h.view.update(cx, |v, cx| {
        v.presentation._frames = None;
        v.presentation.requests = Some(crate::preview::RequestSender::deferred());
        v.sync_viewport_notice(cx);
        v.dock.as_ref().unwrap().properties.clone()
    });
    super::properties::show(&h, "property-input-draw_order", cx);
    h.in_window(cx, |w, cx| {
        let view = h.view.read(cx);
        let surface = view
            .viewport_surface(view.presentation.viewport_slots[0], cx)
            .unwrap();
        w.focus(&surface.read(cx).focus_handle(cx), cx);
        w.activate_window();
        w.render_frame(cx);
    });
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let count = notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| count.set(count.get() + 1)));
    let counts = panel.read_with(cx, |p, _| p.work_counts());
    h.in_window(cx, |w, cx| {
        w.dispatch_event(
            gpui_kit::ModifiersChangedEvent {
                modifiers: gpui_kit::Modifiers::shift(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    for (key, held, expected) in [("+", false, 100), ("+", true, 200), ("+", true, 300)] {
        h.in_window(cx, |w, cx| {
            w.dispatch_event(
                KeyDownEvent {
                    keystroke: Keystroke::parse_with_os(key, crate::settings::keyboard_os())
                        .unwrap(),
                    is_held: held,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                cx,
            );
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.update_view(cx, |v, w, cx| {
            let doc = v.editor.document().unwrap();
            assert_eq!(
                doc.skeletal_document().mesh(&ids[0]).unwrap().draw_order,
                Some(expected as f32)
            );
            assert_eq!(doc.context().selection.as_ref(), Some(&selected));
            assert_eq!(doc.history_lengths(), history);
            let request = v
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .unwrap();
            v.receive_viewport_frame_in(
                crate::preview::Frame {
                    binding: Some(request.binding),
                    trace_id: request.trace_id,
                    revision: request.revision,
                    canvas: request.canvas,
                    animation: None,
                    stats: (0, 0, 0),
                    image: Ok(crate::preview::test_image()),
                },
                Some(w),
                cx,
            );
            let frame = &v
                .modeling_frame()
                .unwrap()
                .canvas
                .geometry
                .source
                .viewport_frame;
            let order = |id: &str| frame.drawables.iter().find(|d| d.id == id).unwrap();
            assert_eq!(order(&ids[0]).draw_order, expected);
            if expected > 100 {
                assert!(order(&ids[0]).render_order > order(&ids[1]).render_order);
            }
            assert_eq!(
                panel
                    .read(cx)
                    .field_input(schema::mesh::DRAW_ORDER.key)
                    .read(cx)
                    .value()
                    .parse::<i32>()
                    .unwrap(),
                expected
            );
        });
    }
    let after = panel.read_with(cx, |p, _| p.work_counts());
    assert_eq!((counts.0, counts.1), (after.0, after.1));
    assert_eq!(notifications.get(), 0);
    h.in_window(cx, |w, cx| {
        w.dispatch_event(
            gpui_kit::ModifiersChangedEvent::default().to_platform_input(),
            cx,
        );
        w.dispatch_event(
            KeyUpEvent {
                keystroke: Keystroke::parse("=").unwrap(),
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(h.document(cx).history_lengths().0, history.0 + 1);
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        w.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("=").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(
            h.document(cx)
                .skeletal_document()
                .mesh(&ids[0])
                .unwrap()
                .draw_order,
            Some(10.)
        );
        w.press("escape", cx);
        let doc = h.document(cx);
        assert_eq!(
            doc.skeletal_document().mesh(&ids[0]).unwrap().draw_order,
            Some(0.)
        );
        assert_eq!(doc.history_lengths().0, history.0);
    });
}

#[gpui_kit::test]
fn animation_parameter_slider_presents_each_candidate_and_commits_one_edit(
    cx: &mut TestAppContext,
) {
    use super::canvas::common::present_motion;
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    use zipzi_editor_core::{AnimationEvaluator, EditorCommand, TimelineChannelId};
    let (doc, assets) = super::document_fixture::sample_document_with_parameters(2).unwrap();
    let id = doc.parameters()[0].id.clone();
    let h = setup_with_document(cx, doc, assets);
    let mut evaluator = AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::Parameters, None, w, cx);
        });
        w.click("parameters-filter-related", cx);
        crate::workspace::choose_layout(w, "layout-default", cx);
        let (document, history) = h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor.create_timeline_motion(doc).unwrap();
            v.editor.seek_timeline(doc, 0.4).unwrap();
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::Parameters, None, w, cx);
            v.redraw(cx);
            (doc, v.editor.document().unwrap().history_lengths())
        });
        w.render_frame(cx);
        let panel = h.view.read(cx).dock.as_ref().unwrap().parameters.clone();
        let channel = TimelineChannelId::Property(StateProperty::Parameter {
            parameter: id.clone(),
        });
        // The filter survives the mode switch. Without a workspace selection,
        // the full list remains available even on an unbound document.
        assert_eq!(w.find("parameters-filter-related").checked(), Some(true));
        assert!(w.find(format!("parameter-row-{id}")).visible());
        w.click("parameters-filter-related", cx);
        w.render_frame(cx);
        let bounds = w
            .within(format!("parameter-row-{id}"))
            .find("slider-bar-container")
            .bounds();
        let position = |fraction: f32| {
            point(
                bounds.left() + bounds.size.width * fraction,
                bounds.center().y,
            )
        };
        let start = point(bounds.left() + px(2.), bounds.center().y);
        for cancel in [true, false] {
            press(w, start, cx);
            assert!(
                panel.read(cx).benchmark_slider_dragging(),
                "head editable: {}, error: {:?}, channel: {:?}",
                h.editor(cx).motion_head_editable(),
                h.view.read(cx).feedback.error,
                h.editor(cx).motion_field_command(&channel, None)
            );
            let mut previous = None;
            for fraction in [0.4, 0.8] {
                slide(w, position(fraction), false, cx);
                w.simulate_next_frame(cx);
                h.view.update(cx, |v, cx| {
                    let sampled = v.editor.motion_field_value(&channel).unwrap();
                    assert!((sampled - fraction).abs() < 0.06, "{sampled} vs {fraction}");
                    let rows = v.editor.timeline_projection().unwrap().rows.clone();
                    if let Some(previous) = previous.as_ref() {
                        assert!(std::sync::Arc::ptr_eq(previous, &rows));
                    }
                    previous = Some(rows);
                    assert!(v.editor.timeline_edit().is_some());
                    assert_eq!(v.editor.document().unwrap().history_lengths(), history);
                    present_motion(v, cx, &mut evaluator);
                    assert_eq!(
                        v.editor
                            .animation()
                            .unwrap()
                            .presented
                            .as_ref()
                            .unwrap()
                            .parameters[&id],
                        sampled
                    );
                    assert_eq!(panel.read(cx).parameter_display_in_test(&id, cx).0, sampled);
                });
            }
            if cancel {
                w.press("escape", cx);
            }
            release(w, position(0.8), cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert!(editor.timeline_edit().is_none());
            if cancel {
                assert!(editor.timeline_projection().unwrap().rows.is_empty());
                assert_eq!(editor.document().unwrap().history_lengths(), history);
            } else {
                assert_eq!(
                    editor.document().unwrap().history_lengths().0,
                    history.0 + 1
                );
                let p = editor.timeline_projection().unwrap();
                let track = &p.tracks[&p.channel(&channel).unwrap().tracks[0]];
                assert!(
                    track
                        .keys
                        .iter()
                        .any(|key| (key.time - 0.4).abs() < 1e-5 && key.value > 0.7)
                );
                h.view.update(cx, |v, cx| {
                    v.editor.execute_for(document, EditorCommand::Undo).unwrap();
                    assert!(v.editor.timeline_projection().unwrap().rows.is_empty());
                    v.redraw(cx);
                });
            }
        }
    });
}

#[gpui_kit::test]
fn animation_parameter_number_drag_updates_one_candidate_or_cancels(cx: &mut TestAppContext) {
    use super::canvas::common::present_motion;
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{AnimationEvaluator, EditorCommand, PanelKind, TimelineChannelId};
    let (doc, assets) = super::document_fixture::sample_document_with_parameters(2).unwrap();
    let id = doc.parameters()[0].id.clone();
    let channel = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: id.clone(),
    });
    let h = setup_with_document(cx, doc, assets);
    let (document, history) = h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor.create_timeline_motion(doc).unwrap();
            v.editor.seek_timeline(doc, 0.4).unwrap();
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Parameters, None, w, cx);
            v.redraw(cx);
            (doc, v.editor.document().unwrap().history_lengths())
        })
    });
    let mut evaluator = AnimationEvaluator::default();
    for cancel in [true, false] {
        let origin = h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let origin = w.find(format!("parameter-value-{id}")).bounds().center();
            press(w, origin, cx);
            assert!(h.view.read(cx).editor.timeline_edit().is_none());
            origin
        });
        let at = |dx| point(origin.x + px(dx), origin.y);
        cx.run_until_parked();
        let notifications = Rc::new(Cell::new(0));
        let seen = notifications.clone();
        let observer = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
        let mut identity = None;
        let mut revision = 0;
        let mut previous = 0.;
        let mut previous_rows = None;
        let mut projections = None;
        for dx in [18., 36., 60., 0., 60.] {
            h.in_window(cx, |w, cx| slide(w, at(dx), false, cx));
            cx.run_until_parked();
            h.in_window(cx, |w, cx| {
                w.render_frame(cx);
                h.view.update(cx, |v, cx| {
                    let token = v.editor.timeline_edit().expect("live number edit").identity;
                    assert_eq!(*identity.get_or_insert(token.edit), token.edit);
                    assert!(token.revision > revision);
                    revision = token.revision;
                    let value = v.editor.motion_field_value(&channel).unwrap();
                    let rows = v.editor.timeline_projection().unwrap().rows.clone();
                    if dx == 0. {
                        assert_eq!(value, 0.);
                        assert!(rows.is_empty());
                        previous_rows = None;
                    } else {
                        assert!(value > previous, "{previous} -> {value}");
                        if let Some(before) = &previous_rows {
                            assert!(std::sync::Arc::ptr_eq(before, &rows));
                        }
                        previous_rows = Some(rows);
                    }
                    previous = value;
                    assert_eq!(v.editor.document().unwrap().history_lengths(), history);
                    present_motion(v, cx, &mut evaluator);
                    let presented = v.editor.animation().unwrap().presented.as_ref().unwrap();
                    assert_eq!(presented.parameters[&id], value);
                    let dock = v.dock.as_ref().unwrap();
                    let (slider, text) =
                        dock.parameters.read(cx).parameter_display_in_test(&id, cx);
                    assert_eq!(slider, value);
                    assert_eq!(text.parse::<f32>().unwrap(), value);
                    let builds = dock.properties.read(cx).work_counts().0;
                    assert_eq!(*projections.get_or_insert(builds), builds);
                });
                let row = w.within(format!("parameter-value-{id}"));
                let surface = row.find("slide-number-surface");
                assert_eq!(
                    surface.value().unwrap(),
                    crate::ui::slide_number_input::format_one_decimal(previous.into())
                );
            });
            cx.run_until_parked();
            assert_eq!(
                notifications.get(),
                0,
                "number drag notified the editor owner"
            );
        }
        drop(observer);
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, at(60.), cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert!(editor.timeline_edit().is_none());
            if cancel {
                assert_eq!(editor.document().unwrap().history_lengths(), history);
            } else {
                assert_eq!(
                    editor.document().unwrap().history_lengths().0,
                    history.0 + 1
                );
                assert_eq!(editor.motion_field_value(&channel), Some(previous));
                h.view.update(cx, |v, cx| {
                    v.editor.execute_for(document, EditorCommand::Undo).unwrap();
                    v.redraw(cx);
                });
            }
            assert!(
                h.view
                    .read(cx)
                    .editor
                    .timeline_projection()
                    .unwrap()
                    .rows
                    .is_empty()
            );
        });
    }
}

#[gpui_kit::test]
fn setup_parameter_audition_restores_inputs_and_pose(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::point;
    use zipzi_editor_core::{EditTarget, EditorCommand};

    let (mut doc, assets) = super::document_fixture::rectangle_document(true).unwrap();
    let axis = doc
        .parameters()
        .into_iter()
        .find(|p| p.name == "Pose")
        .unwrap()
        .id;
    let mesh = uuid::Uuid::from_u128(902).to_string();
    doc.set_preview_parameter(&axis, 0.2).unwrap();
    let h = setup_with_document(cx, doc, assets);
    h.in_window(cx, |w, _| w.activate_window());
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let x = |cx: &mut gpui_kit::App| {
            h.view.update(cx, |v, _| {
                v.editor
                    .preview()
                    .unwrap()
                    .canvas
                    .unwrap()
                    .geometry
                    .mesh(&mesh)
                    .unwrap()
                    .vertices[2]
                    .1
                    .x
            })
        };
        let base = x(cx);
        let history = h.document(cx).history_lengths();
        for exit in ["escape", "click", "cancel"] {
            let b = w
                .within(format!("parameter-row-{axis}"))
                .find("slider-bar-container")
                .bounds();
            let at = |f: f32| point(b.left() + b.size.width * f, b.center().y);
            assert!(w.try_find("setup-preview-light").is_none());
            press(w, at(0.2), cx);
            let mut last = base;
            for f in [0.4, 0.7] {
                slide(w, at(f), false, cx);
                w.simulate_next_frame(cx);
                w.render_frame(cx);
                assert!(w.try_find("setup-preview-light").is_some());
                assert_eq!(h.editor(cx).edit_target(), EditTarget::SetupPreview);
                let next = x(cx);
                assert!(next > last, "{next} <= {last}");
                last = next;
            }
            if exit == "cancel" {
                slide(w, at(0.9), false, cx);
                w.press("escape", cx);
                release(w, at(0.9), cx);
            } else {
                release(w, at(0.8), cx);
                assert!(x(cx) > last);
                assert!(h.editor(cx).read_only_preview());
                h.view.update(cx, |v, _| {
                    assert!(
                        v.editor
                            .execute(EditorCommand::PreviewOpacity(0.3))
                            .is_err()
                    )
                });
                if exit == "click" {
                    w.render_frame(cx);
                    w.click("parameters-reset-defaults", cx);
                    assert_eq!(h.document(cx).parameters()[0].value, 0.);
                    assert!(h.editor(cx).read_only_preview());
                    w.click("edit-setup", cx);
                } else {
                    w.press("escape", cx);
                }
            }
            w.simulate_next_frame(cx);
            w.render_frame(cx);
            assert_eq!(h.editor(cx).edit_target(), EditTarget::Setup);
            assert!(w.try_find("setup-preview-light").is_none());
            assert_eq!(h.document(cx).parameters()[0].value, 0.2);
            assert_eq!(x(cx), base);
            assert_eq!(h.document(cx).history_lengths(), history);
            assert!(!h.document(cx).modified());
        }
    });
}

#[gpui_kit::test]
fn setup_trial_toolbar_keeps_sliders_and_expression_in_one_preview(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    use super::slide_number_input::{press, release, slide};
    use zipzi_editor_core::EditTarget;
    let (doc, assets) = super::document_fixture::combined_animation_document().unwrap();
    let axis = doc.parameters()[0].clone();
    let expression = doc.expression_resources()[0].id.clone();
    let history = doc.history_lengths();
    let h = setup_with_document(cx, doc, assets);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        w.render_frame(cx);
        assert!(w.try_find("physics-cursor-preview").is_none());
        assert!(w.try_find("animation-preview-effects").is_none());
        use zipzi_editor_core::SetupPreviewEffect::*;
        for effect in [Mouse, Blink, Breath, Physics] {
            assert!(h.editor(cx).setup_effect_enabled(effect));
        }
        super::animation::toggle_setup_effect(w, "setup-blink", cx);
        assert_eq!(
            h.editor(cx).edit_target(),
            zipzi_editor_core::EditTarget::Setup
        );
        assert!(w.try_find("setup-preview-light").is_none());
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        super::animation::toggle_setup_effect(w, "setup-preview-start", cx);
        w.render_frame(cx);
        assert!(w.find("setup-preview-light").visible());
        assert!(h.editor(cx).cursor_physics_active());
        assert!(w.try_find("physics-manual").is_none());
        use zipzi_editor_core::SetupPreviewEffect::*;
        assert!(!h.editor(cx).setup_effect_enabled(Blink));
        assert!(h.editor(cx).setup_effect_enabled(Breath));
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        super::animation::toggle_setup_effect(w, "setup-blink", cx)
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        use zipzi_editor_core::SetupPreviewEffect::*;
        w.render_frame(cx);
        assert!(h.editor(cx).setup_effect_enabled(Blink));
        assert!(h.editor(cx).setup_effect_enabled(Breath));
        assert!(h.editor(cx).animation().unwrap().preview_effects().physics);
        let b = w
            .within(format!("parameter-row-{}", axis.id))
            .find("slider-bar-container")
            .bounds();
        let at = |f: f32| gpui_kit::point(b.left() + b.size.width * f, b.center().y);
        press(w, at(0.2), cx);
        for f in [0.4, 0.75] {
            slide(w, at(f), false, cx);
            w.simulate_next_frame(cx);
            w.render_frame(cx);
            let value = h.document(cx).parameters()[0].value;
            assert_ne!(value, axis.value);
            assert_eq!(
                h.editor(cx)
                    .animation()
                    .unwrap()
                    .physics_preview
                    .manual_value(&axis.id, axis.default_value),
                value
            );
        }
        release(w, at(0.75), cx);
        super::animation::click_expression(&h, w, 0, cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).animation().unwrap().preview_expression(),
            Some(expression.as_str())
        );
        assert!(h.editor(cx).cursor_physics_active());
        w.press("escape", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).edit_target(), EditTarget::Setup);
        assert!(!h.editor(cx).animation().unwrap().physics_preview.manual);
        assert_eq!(h.document(cx).parameters()[0].value, axis.value);
        assert_eq!(h.document(cx).history_lengths(), history);
        assert!(w.try_find("setup-preview-light").is_none());
        w.simulate_next_frame(cx);
        w.render_frame(cx);
        press(w, at(0.2), cx);
        for f in [0.4, 0.75] {
            slide(w, at(f), false, cx);
            w.simulate_next_frame(cx);
            w.render_frame(cx);
            for effect in [Mouse, Blink, Breath, Physics] {
                assert!(h.editor(cx).setup_effect_enabled(effect));
            }
            assert!(
                h.editor(cx)
                    .animation()
                    .unwrap()
                    .preview_expression()
                    .is_none()
            );
        }
        release(w, at(0.75), cx);
        w.click("edit-setup", cx);
        assert_eq!(h.editor(cx).edit_target(), EditTarget::Setup);
        assert_eq!(h.document(cx).parameters()[0].value, axis.value);
        assert_eq!(h.document(cx).history_lengths(), history);
    });
}
