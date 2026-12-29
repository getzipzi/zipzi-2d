use super::{document_fixture, setup_with_document};
use gpui_kit::{TestAppContext, point, px, size, test::TestWindowExt};
use zipzi_editor_core::CommandId;

#[gpui_kit::test]
fn interactive_preview_routes_left_drag_to_standard_parameters(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{
        InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta,
        ScrollEvent, VisualTestContext,
    };
    use zipzi_editor_core::{ObjectKind, ObjectRef, ViewportInteractionKind};

    let (mut document, assets) = document_fixture::combined_animation_document().unwrap();
    let asset = document.physics_definition().unwrap();
    let input = asset.data.settings[0].inputs[0]
        .source
        .parameter_id()
        .unwrap();
    document
        .set_object_property(
            &ObjectRef::new(ObjectKind::Parameter, input),
            "runtime_id",
            serde_json::json!("ParamAngleX"),
        )
        .unwrap();
    let history = document.history_lengths();
    let default = document.parameter_draft(input).unwrap().default_value;
    let harness = setup_with_document(cx, document, assets);
    cx.simulate_window_resize(harness.window, size(px(1200.), px(1000.)));
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::AnimationWorkspace, window, cx);
            view.reset_layout(window, cx);
            view.dock.as_ref().unwrap().show_assets(
                zipzi_editor_core::AssetKind::Physics,
                window,
                cx,
            );
        });
        window.render_frame(cx);
        super::animation::toggle_setup_effect(window, "physics-parameter-mapping", cx);
        window.render_frame(cx);
        assert!(window.find("cursor-mapping-actions").visible());
        assert!(!harness.editor(cx).cursor_physics_active());
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        assert_eq!(
            harness.editor(cx).edit_target(),
            zipzi_editor_core::EditTarget::Setup
        );
        assert!(window.try_find("setup-preview-light").is_none());
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        super::animation::toggle_setup_effect(window, "setup-preview-start", cx);
        window.render_frame(cx);
        let bounds = window.find("canvas-body").bounds();
        let center = bounds.center();
        press(window, center, cx);
        window.render_frame(cx);
        let end = center + point(bounds.size.width * 0.4, px(0.));
        slide(window, end, false, cx);
        let sample_time = harness.view.update(cx, |view, _| {
            assert!(view.editor.cursor_physics_active());
            assert_eq!(
                view.editor.current_viewport_interaction().unwrap().kind,
                ViewportInteractionKind::CursorPreview
            );
            let time = view.editor.animation().unwrap().time + 0.04;
            view.editor.advance_animation_clock(time);
            let sample = view
                .editor
                .animation()
                .unwrap()
                .physics_preview
                .inputs
                .last()
                .unwrap();
            assert_eq!(sample.parameter, input);
            assert!(sample.value.is_some_and(|value| value > default));
            time
        });
        release(window, end, cx);
        harness.view.update(cx, |view, _| {
            assert!(view.editor.current_viewport_interaction().is_none());
            view.editor.advance_animation_clock(sample_time + 0.3);
            assert_eq!(
                view.editor
                    .animation()
                    .unwrap()
                    .physics_preview
                    .inputs
                    .last()
                    .unwrap()
                    .value,
                None
            );
            assert_eq!(view.editor.document().unwrap().history_lengths(), history);
        });
        // A release must restore manual input instead of forcing the default.
        harness.view.update(cx, |view, _| {
            let id = view.editor.active_id().unwrap();
            view.editor.set_physics_input(id, input, 0.35).unwrap();
        });
        press(window, center, cx);
        slide(window, end, false, cx);
        harness.view.update(cx, |view, _| {
            view.editor.advance_animation_clock(sample_time + 0.6);
        });
        release(window, end, cx);
        harness.view.update(cx, |view, _| {
            view.editor.advance_animation_clock(sample_time + 1.);
            let inputs = &view.editor.animation().unwrap().physics_preview;
            assert_eq!(inputs.manual_value(input, default), 0.35);
        });
        press(window, center, cx);
    });
    VisualTestContext::from_window(harness.window, cx).deactivate_window();
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        harness.view.update(cx, |view, cx| {
            assert!(view.editor.cursor_physics_active());
            assert!(view.editor.current_viewport_interaction().is_none());
            view.run_command(CommandId::ModelingWorkspace, window, cx);
            view.run_command(CommandId::AnimationWorkspace, window, cx);
            assert!(view.editor.cursor_physics_active());
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        super::animation::toggle_setup_effect(window, "physics-parameter-mapping", cx);
        window.render_frame(cx);
        assert!(
            window
                .find("object-property-eye_blink_parameters")
                .visible()
        );
        assert!(window.find("object-property-lip_sync_parameters").visible());
        assert!(window.find("object-property-breath_parameters").visible());
        assert!(window.find("cursor-mapping-actions").visible());
        let effect_select = window
            .within("property-select-eye_blink_parameters")
            .find("input")
            .bounds();
        let mouse_select = window.within("cursor-mapping-add").find("input").bounds();
        assert_eq!(mouse_select.left(), effect_select.left());
        assert_eq!(mouse_select.size, effect_select.size);
        assert_eq!(
            window.find("cursor-mapping-table").role(),
            Some(gpui::Role::Table)
        );
        let row = window.find(format!("cursor-mapping-row-{input}")).bounds();
        for (column, field) in ["cursor_axis", "cursor_influence", "cursor_reversed"]
            .into_iter()
            .enumerate()
        {
            let header = window
                .find(format!("cursor-mapping-column-{}", column + 1))
                .bounds();
            let field = window
                .find(format!("object-property-{field}-{input}"))
                .bounds();
            assert_eq!(header.left(), field.left());
            assert!(row.top() <= field.top() && field.bottom() <= row.bottom());
        }
        window.click(format!("property-select-cursor_axis-{input}"), cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        let table = window.find("cursor-mapping-table").bounds();
        window.dispatch_event(
            ScrollEvent {
                position: point(table.center().x, table.top() + px(6.)),
                delta: ScrollDelta::Pixels(point(px(-160.), px(0.))),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        assert_eq!(
            window.find("cursor-mapping-column-3").bounds().left(),
            window
                .find(format!("object-property-cursor_reversed-{input}"))
                .bounds()
                .left(),
        );
        window.click(format!("property-toggle-cursor_reversed-{input}"), cx);
        window.render_frame(cx);
        let influence = window
            .within(format!("property-input-cursor_influence-{input}"))
            .find_by_label(crate::t!("physics.cursor_influence").as_ref())
            .bounds()
            .center();
        press(window, influence, cx);
        release(window, influence, cx);
        window.press("secondary-a", cx);
        window.input("65.25", cx);
        window.press("enter", cx);
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            let bindings = view.editor.document().unwrap().cursor_preview_bindings();
            assert_eq!(
                bindings[input].axis,
                zipzi_editor_core::CursorPreviewAxis::RightX
            );
            assert_eq!(bindings[input].influence_percent, 65.25);
            assert!(bindings[input].reversed);
        });
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        super::animation::toggle_setup_effect(window, "setup-preview-start", cx);
        window.render_frame(cx);
        let position = window.find("canvas-body").bounds().center();
        window.dispatch_event(
            MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Right,
                position,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor.current_viewport_interaction().unwrap().kind,
                ViewportInteractionKind::CursorPreview
            );
        });
        window.render_frame(cx);
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Right,
                position,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.click("edit-setup", cx);
        window.render_frame(cx);
        window.click("cursor-mapping-clear", cx);
        harness.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert!(doc.cursor_preview_bindings().is_empty());
            assert!(doc.has_custom_cursor_preview_bindings());
            assert_eq!(doc.history_lengths(), (history.0 + 4, 0));
        });
        window.render_frame(cx);
        window.within("cursor-mapping-add").click("input", cx);
        window.input("ParamY", cx);
    });
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(160));
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        let output = harness.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            let output = doc
                .parameters()
                .into_iter()
                .find(|p| p.name == "Physics output")
                .unwrap();
            assert!(doc.cursor_preview_bindings().contains_key(&output.id));
            output.id
        });
        assert!(
            window
                .find(format!("cursor-mapping-row-{output}"))
                .visible()
        );
        let remove = format!("cursor-remove-{output}");
        let table = window.find("cursor-mapping-table").bounds();
        let button = window.find(remove.clone()).bounds();
        assert!(
            button.right() <= table.right(),
            "remove button is clipped: {button:?} outside {table:?}"
        );
        window.click(remove, cx);
        harness.view.read_with(cx, |view, _| {
            assert!(
                !view
                    .editor
                    .document()
                    .unwrap()
                    .cursor_preview_bindings()
                    .contains_key(&output),
                "remove did not commit: {:?}, button {button:?} in {table:?}",
                view.feedback.error,
            );
        });
        window.render_frame(cx);
        assert!(
            window
                .try_find(format!("cursor-mapping-row-{output}"))
                .is_none()
        );
        window.click("cursor-mapping-defaults", cx);
        harness.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert!(!doc.has_custom_cursor_preview_bindings());
            assert!(doc.cursor_preview_bindings().contains_key(input));
        });
    });
}

#[gpui_kit::test]
fn adding_physics_channels_preserves_bindings_after_runtime_id_reuse(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (mut document, assets) = document_fixture::combined_animation_document().unwrap();
    let original = document.physics_definition().unwrap().as_ref().clone();
    let input = original.data.settings[0].inputs[0]
        .source
        .parameter_id()
        .unwrap()
        .to_owned();
    let output = original.data.settings[0].outputs[0]
        .destination
        .parameter_id()
        .unwrap()
        .to_owned();
    document
        .set_object_property(
            &ObjectRef::new(ObjectKind::Parameter, &output),
            "runtime_id",
            serde_json::json!("RenamedY"),
        )
        .unwrap();
    document
        .set_object_property(
            &ObjectRef::new(ObjectKind::Parameter, &input),
            "runtime_id",
            serde_json::json!("ParamY"),
        )
        .unwrap();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.resize(size(px(1100.), px(1200.)));
        harness.view.update(cx, |view, cx| {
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
        for output_channel in [false, true] {
            if output_channel {
                window.click("physics-fold-physics-inputs", cx);
                window.render_frame(cx);
                window.click("physics-fold-physics-chain", cx);
                window.render_frame(cx);
            }
            let id = format!("physics-channel-{output_channel}-0");
            reveal_field(window, &id, cx);
            window.click(id, cx);
            window.render_frame(cx);
            harness.view.read_with(cx, |view, _| {
                let asset = view
                    .editor
                    .document()
                    .unwrap()
                    .physics_definition()
                    .unwrap();
                let rig = &asset.data.settings[0];
                assert_eq!(rig.inputs[0], original.data.settings[0].inputs[0]);
                assert_eq!(rig.outputs[0], original.data.settings[0].outputs[0]);
                assert_eq!(rig.inputs.len(), 2);
                if output_channel {
                    assert_eq!(rig.outputs.len(), 2);
                    assert_eq!(
                        rig.outputs[1].destination,
                        zipzi_core::document::PhysicsTarget::Unspecified
                    );
                } else {
                    assert_eq!(
                        rig.inputs[1].source,
                        zipzi_core::document::PhysicsTarget::Unspecified
                    );
                }
            });
        }
    });
}

#[gpui_kit::test]
fn physics_list_and_properties_are_visible_together_and_numbers_commit_once_or_cancel(
    cx: &mut TestAppContext,
) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::component::dock::{DockPlacement, PanelId};
    let (document, assets) = document_fixture::combined_animation_document().unwrap();
    let original = document.physics_definition().unwrap().data.settings[0].inputs[0].weight;
    let harness = setup_with_document(cx, document, assets);
    let origin = harness.in_window(cx, |window, cx| {
        window.resize(size(px(1000.), px(1200.)));
        window.activate_window();
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::AnimationWorkspace, window, cx);
            view.reset_layout(window, cx);
            let dock = view.dock.as_ref().unwrap();
            let tree = dock.area.read(cx).layout(DockPlacement::Center).unwrap();
            assert_ne!(
                tree.find_panel_node(PanelId::from(dock.properties.entity_id())),
                tree.find_panel_node(PanelId::from(dock.assets.entity_id()))
            );
            dock.show_assets(zipzi_editor_core::AssetKind::Physics, window, cx);
        });
        window.render_frame(cx);
        window.click(("physics-group-row", 0usize), cx);
        window.render_frame(cx);
        assert!(window.try_find("physics-number-Fps").is_none());
        assert!(window.try_find("physics-play").is_none());
        assert!(window.try_find("physics-reset-inputs").is_none());
        assert!(window.try_find("physics-stabilize").is_none());
        // Exercise live authoring independently of the read-only viewport trial.
        harness.view.update(cx, |v, cx| {
            v.editor
                .set_physics_manual(v.editor.active_id().unwrap(), true)
                .unwrap();
            v.redraw(cx);
        });
        window.render_frame(cx);
        let origin = window
            .within("physics-number-InputWeight(0)")
            .find("slide-number-input")
            .bounds()
            .center();
        press(window, origin, cx);
        origin
    });
    harness.in_window(cx, |window, cx| {
        slide(window, origin - point(px(80.), px(0.)), false, cx)
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        assert!(
            view.editor
                .document()
                .unwrap()
                .physics_definition()
                .unwrap()
                .data
                .settings[0]
                .inputs[0]
                .weight
                < original
        );
    });
    harness.in_window(cx, |window, cx| {
        release(window, origin - point(px(80.), px(0.)), cx)
    });
    harness.view.read_with(cx, |view, _| {
        assert!(view.editor.animation().unwrap().playing);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0))
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        press(window, origin, cx);
        slide(window, origin - point(px(160.), px(0.)), false, cx);
        window.press("escape", cx);
        release(window, origin - point(px(160.), px(0.)), cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert!(view.editor.animation().unwrap().playing);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0))
    });
}

#[gpui_kit::test]
fn physics_group_actions_and_manual_controls_keep_preview_out_of_history(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (document, assets) = document_fixture::combined_animation_document().unwrap();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.resize(size(px(1000.), px(1200.)));
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::AnimationWorkspace, window, cx);
            view.reset_layout(window, cx);
            view.editor
                .set_physics_bypass(view.editor.active_id().unwrap(), true)
                .unwrap();
            view.dock.as_ref().unwrap().show_assets(
                zipzi_editor_core::AssetKind::Physics,
                window,
                cx,
            );
        });
        window.render_frame(cx);
        let toolbar = window.within("canvas-zoom-toolbar");
        assert!(toolbar.try_find("physics-manual").is_none());
        assert_eq!(
            harness.editor(cx).edit_target(),
            zipzi_editor_core::EditTarget::Setup
        );
        assert!(window.try_find("setup-preview-light").is_none());
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        super::animation::toggle_setup_effect(window, "setup-preview-start", cx);
        assert!(
            harness
                .editor(cx)
                .animation()
                .unwrap()
                .preview_effects()
                .physics
        );
        assert!(window.find("setup-preview-light").visible());
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        super::animation::toggle_setup_effect(window, "setup-preview-stop", cx);
        assert_eq!(
            harness.editor(cx).edit_target(),
            zipzi_editor_core::EditTarget::Setup
        );
        window.render_frame(cx);
        window.click(("physics-group-row", 0usize), cx);
        window.render_frame(cx);
    });
    physics_context_action(&harness, cx, 0, "Duplicate");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
    });
    cx.simulate_prompt_answer("Continue Paste");
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor
                    .document()
                    .unwrap()
                    .physics_definition()
                    .unwrap()
                    .data
                    .settings
                    .len(),
                2
            )
        });
    });
    physics_context_action(&harness, cx, 1, "Delete");
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        assert!(window.try_find("tree-deletion-dialog").is_some());
        window.click("tree-deletion-submit", cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("tree-deletion-dialog").is_none(),
            "review did not close: {:?}; edit: {:?}",
            window
                .try_find("business-dialog-reason")
                .and_then(|e| e.label().map(str::to_owned)),
            harness.view.read(cx).feedback.error
        );
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor
                    .document()
                    .unwrap()
                    .physics_definition()
                    .unwrap()
                    .data
                    .settings
                    .len(),
                1
            )
        });
        super::animation::toggle_setup_effect(window, "setup-preview-start", cx);
        window.render_frame(cx);
        window.click("physics-reset-inputs", cx);
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            assert!(view.editor.animation().unwrap().playing)
        });
        // Move the chain into view in the short, docked inspector.
        window.click("physics-fold-physics-inputs", cx);
        window.render_frame(cx);
        let canvas = window.find("physics-chain-viewport").bounds();
        let settle = window.find("physics-stabilize").bounds();
        assert!(settle.left() >= canvas.left() && settle.right() <= canvas.right());
        assert!(settle.top() >= canvas.top() && settle.top() <= canvas.top() + px(6.));
        window.click("physics-stabilize", cx);
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            let animation = view.editor.animation().unwrap();
            assert!(animation.physics_preview.manual);
            assert!(!animation.physics_preview.bypass);
            assert!(animation.physics_preview.stabilized);
            assert!(animation.playing);
            assert_eq!(view.editor.document().unwrap().history_lengths(), (2, 0));
        });
        window.click("edit-setup", cx);
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            let animation = view.editor.animation().unwrap();
            assert!(!animation.physics_preview.manual);
            assert!(animation.physics_preview.bypass);
            assert_eq!(
                view.editor.edit_target(),
                zipzi_editor_core::EditTarget::Setup
            );
        });
    });
}

#[gpui_kit::test]
fn physics_table_cells_keep_their_mapping_and_paired_fields_stay_inline(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    let (document, assets) = document_fixture::combined_animation_document().unwrap();
    let physics = document.physics_definition().unwrap();
    let rig = &physics.data.settings[0];
    let first = rig.inputs[0].weight;
    let node = crate::properties::physics::field_key("output_node", 0, rig);
    let harness = setup_with_document(cx, document, assets);
    let origin = harness.in_window(cx, |window, cx| {
        window.resize(size(px(1100.), px(1200.)));
        window.activate_window();
        harness.view.update(cx, |view, cx| {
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
        window.click("physics-channel-false-0", cx);
        window.render_frame(cx);
        assert!(window.try_find("physics-input-table").is_some());
        assert!(window.try_find("physics-output-table").is_some());
        assert_eq!(
            window
                .find(format!("property-select-{}", node.identity()))
                .value(),
            Some("1")
        );
        assert!(window.try_find("physics-fit-chain").is_none());
        let limit = crate::ui::compact::scaled(crate::ui::compact::HEADER_CONTROL, cx) + px(0.5);
        for button in ["physics-channel-false-0", "physics-add-node"] {
            assert!(
                window.find(button).bounds().size.height <= limit,
                "{button} is not compact"
            );
        }
        let graph = window.find("physics-chain-viewport").bounds().size;
        assert!(graph.height > px(0.));
        let settings = window.find("physics-pendulum-settings").bounds();
        let viewport = window.find("physics-chain-viewport").bounds();
        assert!((viewport.top() - settings.top()).abs() <= px(1.));
        assert!((viewport.bottom() - settings.bottom()).abs() <= px(1.));
        let reuse_label = window.find("physics-reuse-label").bounds();
        let reuse_control = window.find("physics-select-Reuse").bounds();
        assert!(reuse_label.bottom() <= reuse_control.top());
        assert!(
            window.find("physics-number-Vertex(1, 0)").bounds().right()
                <= window.find("physics-chain-viewport").bounds().left()
        );
        let label = window.find("property-label-Length").bounds();
        let number = window
            .within("physics-number-Vertex(1, 0)")
            .find("slide-number-input")
            .bounds();
        assert!(label.right() <= number.left() + px(1.));
        assert!((label.center().y - number.center().y).abs() <= px(1.));
        let input_center = |window: &mut gpui_kit::Window| {
            window
                .within("physics-number-InputWeight(1)")
                .find("slide-number-input")
                .bounds()
                .center()
        };
        let viewport = window.find("physics-properties").bounds();
        if !viewport.contains(&input_center(window)) {
            let delta = viewport.center().y - input_center(window).y;
            window.scroll(
                "physics-properties",
                gpui_kit::ScrollDelta::Pixels(point(px(0.), delta)),
                cx,
            );
            window.render_frame(cx);
        }
        let origin = input_center(window);
        assert!(viewport.contains(&origin));
        press(window, origin, cx);
        origin
    });
    harness.in_window(cx, |window, cx| {
        slide(window, origin - point(px(40.), px(0.)), false, cx);
        release(window, origin - point(px(40.), px(0.)), cx);
    });
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        let rig = &document.physics_definition().unwrap().data.settings[0];
        assert_eq!(rig.inputs[0].weight, first);
        assert!(rig.inputs[1].weight < 100.);
        assert_eq!(document.history_lengths(), (2, 0));
    });
}

#[gpui_kit::test]
fn manual_input_drag_updates_before_release_and_uses_one_decimal_display(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    let (document, assets) = document_fixture::combined_animation_document().unwrap();
    let asset = document.physics_definition().unwrap();
    let parameter = asset.data.settings[0].inputs[0]
        .source
        .parameter_id()
        .unwrap()
        .to_owned();
    let harness = setup_with_document(cx, document, assets);
    cx.simulate_window_resize(harness.window, size(px(1200.), px(1000.)));
    let control = format!("physics-number-Manual({parameter:?})");
    let origin = harness.in_window(cx, |window, cx| {
        window.activate_window();
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::AnimationWorkspace, window, cx);
            view.reset_layout(window, cx);
            let id = view.editor.active_id().unwrap();
            let motion = view.editor.document().unwrap().animation_catalog().motions[0]
                .selection
                .clone();
            view.editor.select_motion(id, motion).unwrap();
            view.editor.set_physics_manual(id, true).unwrap();
            view.editor
                .set_physics_input(id, &parameter, 0.723)
                .unwrap();
            view.dock.as_ref().unwrap().show_assets(
                zipzi_editor_core::AssetKind::Physics,
                window,
                cx,
            );
        });
        window.render_frame(cx);
        window.click(("physics-group-row", 0usize), cx);
        window.render_frame(cx);
        let origin = window
            .within(control.clone())
            .find("slide-number-input")
            .bounds()
            .center();
        let text = window
            .within(control.clone())
            .find_by_label(crate::t!("physics.test_input").as_ref())
            .value()
            .map(str::to_owned);
        assert_eq!(text.as_deref(), Some("0.7"));
        press(window, origin, cx);
        origin
    });
    harness.in_window(cx, |window, cx| {
        slide(window, origin - point(px(20.), px(0.)), false, cx);
    });
    let first = harness.view.read_with(cx, |view, _| {
        view.editor
            .animation()
            .unwrap()
            .physics_preview
            .inputs
            .last()
            .unwrap()
            .value
            .unwrap()
    });
    assert!(first < 0.723, "input must update before pointer release");
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        slide(window, origin - point(px(40.), px(0.)), false, cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert!(
            view.editor
                .animation()
                .unwrap()
                .physics_preview
                .inputs
                .last()
                .unwrap()
                .value
                .unwrap()
                < first
        );
        assert!(view.editor.animation().unwrap().playing);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
    });
    harness.in_window(cx, |window, cx| {
        release(window, origin - point(px(40.), px(0.)), cx);
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.press("space", cx);
    });
    harness.view.read_with(cx, |view, _| {
        let animation = view.editor.animation().unwrap();
        assert!(!animation.physics_preview.manual);
        assert!(animation.playing);
    });
}

#[gpui_kit::test]
fn physics_node_deletion_review_keeps_the_selected_node_until_confirmation(
    cx: &mut TestAppContext,
) {
    use zipzi_core::document::{PhysicsEdit, PhysicsPatch, PhysicsProperty, PhysicsRigPatch};
    let (document, assets) = document_fixture::combined_animation_document().unwrap();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.resize(size(px(1100.), px(1200.)));
        harness.view.update(cx, |view, cx| {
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
        window.click("physics-fold-physics-inputs", cx);
        window.render_frame(cx);
        window.click("physics-add-node", cx);
        window.render_frame(cx);
        let selected = harness.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            let asset = view
                .editor
                .document()
                .unwrap()
                .physics_definition()
                .unwrap()
                .as_ref()
                .clone();
            let rig = &asset.data.settings[0];
            let selected = rig.vertices.len() - 1;
            let plan = view
                .editor
                .plan_physics_authoring(
                    document,
                    PhysicsEdit::Patch {
                        patch: PhysicsPatch {
                            asset_id: asset.id.clone(),
                            asset_changes: vec![],
                            rig: Some(PhysicsRigPatch {
                                group_id: rig.id.clone(),
                                changes: vec![PhysicsProperty::OutputNode {
                                    id: rig.outputs[0].id.clone(),
                                    node_id: rig.vertices[selected].id.clone(),
                                }],
                            }),
                        },
                    },
                )
                .unwrap();
            view.editor
                .execute_physics_authoring(document, &plan)
                .unwrap();
            view.redraw(cx);
            selected
        });
        window.render_frame(cx);
        let before = harness.view.read_with(cx, |view, _| {
            view.editor.document().unwrap().history_lengths()
        });
        let control = format!("physics-number-Vertex({selected}, 0)");
        assert!(window.try_find(control.clone()).is_some());
        window.click("physics-delete-node", cx);
        window.render_frame(cx);
        assert!(
            window.try_find(control).is_some(),
            "rejected deletion must preserve the inspected node"
        );
        harness.view.read_with(cx, |view, _| {
            let document = view.editor.document().unwrap();
            assert_eq!(document.history_lengths(), before);
            assert_eq!(
                document.physics_definition().unwrap().data.settings[0]
                    .vertices
                    .len(),
                selected + 1
            );
        });
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find("tree-deletion-dialog").visible());
        window.click("tree-deletion-cancel", cx);
    });
}

fn physics_context_action(h: &super::Harness, cx: &mut TestAppContext, row: usize, label: &str) {
    use gpui_kit::{MouseButton, test::ClickOptions};
    h.in_window(cx, |window, cx| {
        window.click_with_options(
            ("physics-group-row", row),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        );
    });
    cx.run_until_parked();
    h.in_window(cx, |window, cx| {
        for i in 0..32usize {
            if let Some(item) = window.within("popup-menu").try_find(i) {
                if let Some(label) = item.label() {
                    assert!(
                        ![
                            "Move up",
                            "Move down",
                            "Move Earlier in Execution",
                            "Move Later in Execution"
                        ]
                        .iter()
                        .any(|prefix| label.starts_with(prefix)),
                        "Unexpected context action: {label}"
                    );
                }
            }
        }
        let item = (0..16usize)
            .find(|i| {
                window
                    .within("popup-menu")
                    .try_find(*i)
                    .is_some_and(|e| e.label() == Some(label))
            })
            .unwrap_or_else(|| panic!("Missing Physics action: {label}"));
        window.within("popup-menu").click(item, cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn physics_list_toggle_is_undoable_without_selecting_the_group(cx: &mut TestAppContext) {
    use zipzi_editor_core::{BusinessAction as A, ObjectKind as K};

    let (mut document, assets) = document_fixture::combined_animation_document().unwrap();
    let plan = document
        .plan_business(&A::Create(K::PhysicsGroup, None), "Group".into())
        .unwrap();
    document.execute_business(&plan).unwrap();
    let history = document.history_lengths().0;
    let h = setup_with_document(cx, document, assets);
    h.in_window(cx, |window, cx| {
        window.resize(size(px(1200.), px(1200.)));
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Physics, window, cx)
        });
        window.render_frame(cx);
        window.click(("physics-group-row", 0usize), cx);
        window.render_frame(cx);
        let second = ("physics-group-row", 1usize);
        let toggle = "physics-group-enabled";
        assert_eq!(window.within(second).find(toggle).checked(), Some(false));
        window.within(second).click(toggle, cx);
        window.render_frame(cx);
        assert_eq!(window.within(second).find(toggle).checked(), Some(true));
        h.view.read_with(cx, |v, _| {
            assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
            let doc = v.editor.document().unwrap();
            let physics = doc.physics_definition().unwrap();
            assert!(physics.data.settings[0].enabled);
            assert!(!physics.data.settings[1].enabled);
            assert_eq!(
                v.editor.active_inspection().unwrap().object().unwrap().id,
                physics.data.settings[0].id
            );
            assert_eq!(doc.history_lengths().0, history + 1);
        });

        h.view
            .update(cx, |v, cx| v.run_command(CommandId::Undo, window, cx));
        window.render_frame(cx);
        assert_eq!(window.within(second).find(toggle).checked(), Some(false));
        h.view
            .update(cx, |v, cx| v.run_command(CommandId::Redo, window, cx));
        window.render_frame(cx);
        assert_eq!(window.within(second).find(toggle).checked(), Some(true));
        window.within(second).click(toggle, cx);
        window.render_frame(cx);
        assert_eq!(window.within(second).find(toggle).checked(), Some(false));
    });
}

#[gpui_kit::test]
fn physics_list_drag_reorders_execution_once_and_undo_restores_groups(cx: &mut TestAppContext) {
    use zipzi_editor_core::{BusinessAction as A, ObjectKind as K};
    let (mut document, assets) = document_fixture::combined_animation_document().unwrap();
    for _ in 0..2 {
        let plan = document
            .plan_business(&A::Create(K::PhysicsGroup, None), "Group".into())
            .unwrap();
        document.execute_business(&plan).unwrap();
    }
    let original: Vec<_> = document
        .physics_definition()
        .unwrap()
        .data
        .settings
        .iter()
        .map(|g| g.id.clone())
        .collect();
    let history = document.history_lengths();
    let h = setup_with_document(cx, document, assets);
    h.in_window(cx, |window, cx| {
        window.resize(size(px(1200.), px(1200.)));
        crate::workspace::choose_layout(window, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Physics, window, cx)
        });
        window.render_frame(cx);
        for id in [
            "physics-copy-group",
            "physics-delete-group",
            "physics-up-group",
            "physics-down-group",
        ] {
            assert!(window.try_find(id).is_none());
        }
        let from = window.find(("physics-group-row", 2usize)).bounds();
        let to = window.find(("physics-group-row", 0usize)).bounds();
        window.drag(from.center(), point(to.center().x, to.top() + px(2.)), cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let d = v.editor.document().unwrap();
        let order: Vec<_> = d
            .physics_definition()
            .unwrap()
            .data
            .settings
            .iter()
            .map(|g| g.id.clone())
            .collect();
        assert_eq!(
            order,
            vec![
                original[2].clone(),
                original[0].clone(),
                original[1].clone()
            ]
        );
        assert_eq!(d.history_lengths().0, history.0 + 1);
    });
    h.update_view(cx, |v, window, cx| {
        v.run_command(CommandId::Undo, window, cx)
    });
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        let order: Vec<_> = v
            .editor
            .document()
            .unwrap()
            .physics_definition()
            .unwrap()
            .data
            .settings
            .iter()
            .map(|g| g.id.clone())
            .collect();
        assert_eq!(order, original);
    });
}

pub(super) fn reveal_field(window: &mut gpui_kit::Window, id: &str, cx: &mut gpui_kit::App) {
    let target = window.find(id.to_owned());
    if !target.visible() {
        let delta =
            window.find("physics-properties").bounds().center().y - target.bounds().center().y;
        window.scroll(
            "physics-properties",
            gpui_kit::ScrollDelta::Pixels(point(px(0.), delta)),
            cx,
        );
        window.render_frame(cx);
    }
}
