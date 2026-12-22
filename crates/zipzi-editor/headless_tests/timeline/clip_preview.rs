use super::super::{document_fixture, setup_function_document};
use gpui_kit::{TestAppContext, test::TestWindowExt};
use zipzi_contract::kernel_tasks::ClipSelectionMode;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{AnimationEvaluator, TimelineChannelId, TimelineRowId};

#[gpui_kit::test]
fn clip_preview_buttons_compare_restore_and_switch_motion(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = setup_function_document(cx, document, assets);
    let mut evaluator = AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        w.click(("animation-motion", 0usize), cx);
        let parameter = h.document(cx).parameters()[0].clone();
        let row = TimelineRowId::Channel(TimelineChannelId::Property(StateProperty::Parameter {
            parameter: parameter.id.clone(),
        }));
        let history = h.document(cx).history_lengths();
        h.view.update(cx, |v, cx| {
            v.editor
                .seek_timeline(v.editor.active_id().unwrap(), 0.5)
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let mut sample = |cx: &mut gpui_kit::App| {
            h.view.update(cx, |v, cx| {
                super::super::canvas::common::present_motion(v, cx, &mut evaluator);
                v.editor
                    .animation()
                    .unwrap()
                    .presented
                    .as_ref()
                    .unwrap()
                    .parameters[&parameter.id]
            })
        };
        let original = sample(cx);
        assert_ne!(original, parameter.default_value);
        w.render_frame(cx);
        for key in ["solo", "mute"] {
            assert_eq!(
                w.find(format!("timeline-{key}-Parameters"))
                    .bounds()
                    .origin
                    .x,
                w.find(format!("timeline-{key}-{row:?}")).bounds().origin.x,
            );
        }
        w.click(format!("timeline-mute-{row:?}"), cx);
        w.render_frame(cx);
        assert_eq!(sample(cx), parameter.default_value);
        w.render_frame(cx);
        w.click("timeline-clip-compare", cx);
        w.render_frame(cx);
        assert_eq!(sample(cx), original);
        w.render_frame(cx);
        w.click("timeline-clip-compare", cx);
        w.render_frame(cx);
        assert_eq!(sample(cx), parameter.default_value);
        w.render_frame(cx);
        w.click(format!("timeline-solo-{row:?}"), cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx)
                .animation()
                .unwrap()
                .clip_selection()
                .unwrap()
                .mode,
            ClipSelectionMode::Only
        );
        assert_eq!(sample(cx), original);
        w.render_frame(cx);
        w.click("timeline-clip-clear", cx);
        w.render_frame(cx);
        assert!(w.try_find("timeline-clip-clear").is_none());
        w.click("timeline-mute-Parameters", cx);
        w.render_frame(cx);
        assert_eq!(sample(cx), parameter.default_value);
        assert_eq!(h.document(cx).history_lengths(), history);
        w.render_frame(cx);
        w.click(("animation-motion", 1usize), cx);
        w.render_frame(cx);
        assert!(h.editor(cx).animation().unwrap().clip_selection().is_none());
    });
}

#[gpui_kit::test]
fn clip_preview_blink_call_matches_sdk_at_the_same_local_frame(cx: &mut TestAppContext) {
    use zipzi_editor_core::{Document, MotionSelection, PanelKind};
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blink.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let model = doc.skeletal_document();
    let eye = &model.parameter_order()[0];
    let h = setup_function_document(cx, doc, dir);
    let mut evaluator = AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            let d = v.editor.active_id().unwrap();
            v.editor
                .select_motion(
                    d,
                    MotionSelection {
                        clip_id: HAPPY.into(),
                        entry: None,
                    },
                )
                .unwrap();
            v.editor.seek_timeline(d, 1.).unwrap();
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        for (button, mode) in [
            ("timeline-mute-call-blink", ClipSelectionMode::Exclude),
            ("timeline-solo-call-blink", ClipSelectionMode::Only),
        ] {
            w.click(button, cx);
            w.render_frame(cx);
            h.view.update(cx, |v, cx| {
                let selection = v.editor.animation().unwrap().clip_selection().unwrap();
                assert_eq!(selection.mode, mode);
                let mut sdk =
                    zipzi_animation::MotionEditingPreview::for_clip(&model, HAPPY, Some(selection))
                        .unwrap();
                let expected = sdk.sample_elapsed(HAPPY, 1.).unwrap();
                super::super::canvas::common::present_motion(v, cx, &mut evaluator);
                let shown = v.displayed_animation().unwrap();
                assert_eq!(shown.parameters, expected.parameters);
                assert_eq!(
                    shown.parameters[eye],
                    if mode == ClipSelectionMode::Only {
                        0.
                    } else {
                        1.
                    }
                );
            });
            w.render_frame(cx);
        }
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn parameter_tree_preview_filters_the_displayed_shape_and_property(cx: &mut TestAppContext) {
    use zipzi_core::{document::MeshAppearanceChannel, function::FunctionDef};
    use zipzi_editor_core::{Document, FunctionCurveEdit};

    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::open(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/function/calls/face-v53.zipzi"),
    )
    .unwrap();
    let model = doc.skeletal_document();
    let mesh = model.mesh_order()[0].clone();
    let x = model.parameter_order()[0].clone();
    let y = model.parameter_order()[1].clone();
    doc.set_preview_parameters(&[(x.clone(), 15.), (y.clone(), 15.)])
        .unwrap();
    let h = setup_function_document(cx, doc, dir);
    let (axis, history) = h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.show_parameter_axis(id, &x, w, cx);
            let axis = v.editor.document().unwrap().parameter_timeline().unwrap();
            v.editor
                .add_parameter_property(
                    id,
                    axis.source(),
                    &TimelineChannelId::Property(StateProperty::MeshAppearance {
                        mesh: mesh.clone(),
                        channel: MeshAppearanceChannel::Opacity,
                    }),
                )
                .unwrap();
            let doc = v.editor.document().unwrap();
            let property = &doc.parameter_timeline().unwrap().properties[0];
            let model = doc.skeletal_document();
            let Some(FunctionDef::Curve(curve)) = model.function_definition(&property.source)
            else {
                panic!()
            };
            v.editor
                .edit_function_curve(
                    id,
                    &property.source,
                    &curve.initial.id,
                    FunctionCurveEdit::Move {
                        coordinate: 15.,
                        value: -0.5,
                    },
                )
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        (
            h.document(cx).parameter_timeline().unwrap(),
            h.document(cx).history_lengths(),
        )
    });
    let base = model.mesh(&mesh).unwrap().appearance.opacity;
    let group = &axis.groups[0];
    assert_eq!(group.items.len(), 2);
    let property = &axis.properties[0].application;
    let binding = &axis.rows[0].binding;
    let opacity = |cx: &gpui_kit::App| {
        h.editor(cx)
            .evaluated_frame()
            .unwrap()
            .drawables
            .iter()
            .find(|d| d.id == mesh)
            .unwrap()
            .opacity
    };
    let click = |w: &mut gpui_kit::Window, cx: &mut gpui_kit::App, id: String| {
        w.click(id, cx);
        w.render_frame(cx);
    };
    let group_id = format!("{:?}", group.id);
    h.in_window(cx, |w, cx| {
        for button in ["solo", "mute"] {
            let column = |row: &str| w.find(format!("timeline-{button}-{row}")).bounds().origin.x;
            assert_eq!(column(&group_id), column(&format!("property-{property}")));
            assert_eq!(column(&group_id), column(&format!("axis-{binding}")));
        }
        assert_eq!(opacity(cx), 0.25);
        click(w, cx, format!("timeline-mute-property-{property}"));
        assert_eq!(opacity(cx), 0.75);
        click(w, cx, "timeline-clip-compare".into());
        assert_eq!(opacity(cx), 0.25);
        click(w, cx, "timeline-clip-compare".into());
        assert_eq!(opacity(cx), 0.75);
        click(w, cx, format!("timeline-solo-property-{property}"));
        assert_eq!(opacity(cx), base - 0.5);
        click(w, cx, format!("timeline-solo-axis-{binding}"));
        assert_eq!(opacity(cx), 0.25);
        assert_eq!(
            h.document(cx).parameter_timeline().unwrap().selected_ids(),
            axis.selected_ids()
        );
        click(w, cx, format!("timeline-toggle-{group_id}"));
        assert!(w.try_find(format!("property-row-{property}")).is_none());
        assert!(w.try_find(format!("axis-row-{binding}")).is_none());
        click(w, cx, format!("timeline-mute-{group_id}"));
        assert_eq!(opacity(cx), base);
        w.click("timeline-search", cx);
        w.input("opacity", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).function_view_state().unwrap().search,
            "opacity"
        );
        w.find(format!("property-row-{property}"));
        assert!(w.try_find(format!("axis-row-{binding}")).is_none());
        click(w, cx, format!("timeline-mute-{group_id}"));
        assert_eq!(opacity(cx), 0.25);
        assert!(h.document(cx).parameter_preview().is_none());
        w.within("timeline-search").click("clean", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(format!("property-row-{property}")).is_none());
        click(w, cx, format!("timeline-toggle-{group_id}"));
        click(w, cx, format!("timeline-mute-axis-{binding}"));
        assert_eq!(opacity(cx), base - 0.5);
        click(w, cx, "timeline-clip-clear".into());
        assert_eq!(opacity(cx), 0.25);
        click(w, cx, format!("timeline-mute-{group_id}"));
        h.view.update(cx, |v, cx| {
            v.show_panel(zipzi_editor_core::PanelKind::Parameters, w, cx)
        });
        w.render_frame(cx);
        click(w, cx, format!("parameter-name-{y}"));
        assert!(h.document(cx).parameter_preview().is_none());
        assert_eq!(opacity(cx), 0.25);
        assert_eq!(h.document(cx).history_lengths(), history);
    });
}

#[gpui_kit::test]
fn motion_and_parameter_share_property_row_geometry(cx: &mut TestAppContext) {
    let (doc, assets) = document_fixture::animation_document().unwrap();
    let axis = doc.parameters()[0].id.clone();
    let mesh = doc.skeletal_document().mesh_order()[0].clone();
    let h = setup_function_document(cx, doc, assets);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        w.click(("animation-motion", 0usize), cx);
        w.render_frame(cx);
        let geometry =
            |w: &gpui_kit::Window, prefix: &str, id: &str, preview: &str, key: String| {
                let row = w.find(format!("{prefix}-row-{id}")).bounds();
                let label = w.find(format!("{prefix}-label-{id}")).bounds();
                let key = w.find(key).bounds();
                let offset = |name: &str| {
                    w.find(format!("timeline-{name}-{preview}")).bounds().left() - row.left()
                };
                (
                    row.size,
                    offset("solo"),
                    offset("mute"),
                    label.left() - row.left(),
                    row.right() - key.right(),
                    key.size,
                )
            };
        let id = TimelineRowId::Channel(TimelineChannelId::Property(StateProperty::Parameter {
            parameter: axis.clone(),
        }));
        let motion = geometry(
            w,
            "timeline",
            &format!("{id:?}"),
            &format!("{id:?}"),
            format!("timeline-insert-{id:?}"),
        );
        let property = h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.show_parameter_axis(doc, &axis, w, cx);
            let source = v
                .editor
                .document()
                .unwrap()
                .parameter_timeline()
                .unwrap()
                .source();
            v.editor
                .add_parameter_property(
                    doc,
                    source,
                    &TimelineChannelId::Property(StateProperty::MeshAppearance {
                        mesh,
                        channel: zipzi_core::document::MeshAppearanceChannel::Opacity,
                    }),
                )
                .unwrap();
            v.redraw(cx);
            v.editor
                .document()
                .unwrap()
                .parameter_timeline()
                .unwrap()
                .properties[0]
                .application
                .clone()
        });
        w.render_frame(cx);
        w.click("timeline-view-overview", cx);
        w.render_frame(cx);
        let parameter = geometry(
            w,
            "property",
            &property,
            &format!("property-{property}"),
            format!("property-key-{property}"),
        );
        assert_eq!(motion, parameter);
        w.click("timeline-view", cx);
        w.render_frame(cx);
        let curve = geometry(
            w,
            "property",
            &property,
            &format!("property-{property}"),
            format!("property-key-{property}"),
        );
        assert!(curve.0.height > parameter.0.height);
        assert_eq!(curve.4, parameter.4);
    });
}
