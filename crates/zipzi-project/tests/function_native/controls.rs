//! Real public-input applications, as opposed to passing a local grid argument.
use super::*;
use zipzi_animation::{MotionEditingPreview, MotionPreview};
use zipzi_core::{document::ExpressionBlend as Blend, function::*, DrawableFrame, PreviewValues};

const CAT: &[u8] = include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi");
const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
const BLINK: &str = "54000000-0000-4000-8000-000000000003";
fn scalar(call: &str, axis: &str, unit: Unit, coordinate: f32, value: f32) -> FunctionEdit {
    FunctionEdit::ScalarKey {
        owner: CHARACTER_INSTANCE.into(),
        call: call.into(),
        axis: axis.into(),
        unit,
        coordinate,
        value,
    }
}
fn apply(id: &str, call: &str, parameter: &str, blend: Blend) -> FunctionEdit {
    FunctionEdit::ApplyControl {
        id: id.into(),
        call: call.into(),
        output: "value".into(),
        parameter: parameter.into(),
        blend,
        weight: FunctionValue::Constant {
            unit: Unit::Weight,
            value: 1.,
        },
    }
}
fn frame(doc: &DocumentState, inputs: PreviewValues) -> DrawableFrame {
    let mut f = DrawableFrame::default();
    let s = zipzi_core::evaluate_frame(doc, &inputs, &mut f);
    assert!(s.is_ok(), "{s:?}");
    f
}

#[test]
fn character_from_nested_blink_drives_every_grid_and_survives_two_saves() {
    let loaded = load_native_with_resources(CAT).unwrap();
    let base = &loaded.document;
    let eye = &base.parameter_order()[0];
    let smile = &base.parameter_order()[1];
    let source = base.motion_source(BLINK).unwrap();
    let mut doc = prepare(base, |b| {
        b.edit_function_batch(vec![
            scalar("map", smile, Unit::Seconds, 0., 0.),
            scalar("map", smile, Unit::Seconds, 1., 1. / 3.),
            FunctionEdit::AddCall {
                owner: CHARACTER_INSTANCE.into(),
                id: "read".into(),
                function: source.function_id.clone(),
                arguments: vec![FunctionArgument {
                    port: "time".into(),
                    value: FunctionValue::Output {
                        call: "map".into(),
                        output: "value".into(),
                    },
                }],
            },
            FunctionEdit::ApplyPreset {
                owner: CHARACTER_INSTANCE.into(),
                call: "read".into(),
                source_instance: Some(BLINK.into()),
                presets: None,
            },
        ])
    });
    let program = doc.function_snapshot().unwrap();
    let lid = doc
        .function_applications(CHARACTER_INSTANCE)
        .find(|a| a.bone_channel().is_some())
        .unwrap()
        .output_id
        .clone();
    let mut args = Arguments::from([(smile.clone(), 0.5)]);
    let mut workspace = ControlWorkspace::default();
    let mut compact = None;
    let mut playback = args.clone();
    workspace
        .advance(&program, &mut playback, &mut compact)
        .unwrap();
    let resolved = program.apply_controls(&mut args).unwrap();
    assert_eq!(playback, args);
    let checkpoint = compact.clone().unwrap();
    workspace
        .advance(&program, &mut Arguments::new(), &mut compact)
        .unwrap();
    // A physics group may alter Smile before the rig uses the other output.
    args.insert(smile.clone(), 1.);
    let stored = program
        .control_outputs(&args, std::slice::from_ref(&lid), &resolved)
        .unwrap();
    assert_eq!(stored[&lid].scalar(), Some(9.));
    assert_eq!(
        stored,
        program
            .control_outputs(&args, std::slice::from_ref(&lid), &checkpoint)
            .unwrap()
    );
    assert_eq!(
        program
            .sample_outputs(CHARACTER_INSTANCE, &args, &[&lid])
            .unwrap()[&lid]
            .scalar(),
        Some(18.)
    );
    let mut resources = loaded.resources;
    for _ in 0..2 {
        for (x, y) in [(0., 1.), (0.5, 0.5), (1., 0.)] {
            let f = frame(&doc, PreviewValues::from([(smile.clone(), x)]));
            let expected = frame(
                base,
                PreviewValues::from([(smile.clone(), x), (eye.clone(), y)]),
            );
            assert_eq!(f.parameters[0].value, y);
            assert_eq!(f.drawables, expected.drawables);
        }
        let bytes = upgrade(&doc, &resources);
        let saved = load_native_with_resources(&bytes).unwrap();
        assert_eq!(saved.document_version, CURRENT_DOCUMENT_VERSION);
        assert_eq!(
            doc.function_data().unwrap(),
            saved.document.function_data().unwrap()
        );
        doc = saved.document;
        resources = saved.resources;
    }
    assert_eq!(
        doc.function_snapshot()
            .unwrap()
            .control_outputs(&args, &[lid], &resolved)
            .unwrap_err()
            .code,
        "STALE_CONTROL_FRAME"
    );
    let app = doc
        .function_applications(CHARACTER_INSTANCE)
        .find(|a| a.target.control_id().is_some())
        .unwrap();
    // A nested motion's default target has no explicit mix. The inspector
    // must be able to edit its implicit full-strength overwrite.
    assert!(app.weight.is_none());
    let binding = doc
        .function_snapshot()
        .unwrap()
        .weight_binding(&app.id)
        .unwrap();
    assert_eq!(
        binding.current,
        FunctionValue::Constant {
            unit: Unit::Weight,
            value: 1.
        }
    );
    let reduced = prepare(&doc, |b| {
        b.edit_function(binding.connect(FunctionValue::Constant {
            unit: Unit::Weight,
            value: 0.5,
        }))
    });
    assert_eq!(
        frame(&reduced, PreviewValues::from([(smile.clone(), 1.)])).parameters[0].value,
        0.5
    );
    let restored = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::RemoveControl { id: app.id.clone() })
    });
    assert_eq!(
        frame(&restored, PreviewValues::from([(smile.clone(), 1.)])).parameters[0].value,
        1.
    );
}

#[test]
fn ordered_mixes_dynamic_weight_no_feedback_or_double_application() {
    let loaded = load_native_with_resources(CAT).unwrap();
    let base = &loaded.document;
    let eye = &base.parameter_order()[0];
    let smile = &base.parameter_order()[1];
    let mut mul = apply("mul", "factor", eye, Blend::Multiply);
    let FunctionEdit::ApplyControl { weight, .. } = &mut mul else {
        unreachable!()
    };
    *weight = FunctionValue::Output {
        call: "weight".into(),
        output: "value".into(),
    };
    let doc = prepare(base, |b| {
        b.edit_function_batch(vec![
            scalar("delta", smile, Unit::Control, 0., 0.2),
            scalar("factor", smile, Unit::Ratio, 0., 0.5),
            scalar("weight", smile, Unit::Weight, 0., 1.),
            scalar("weight", smile, Unit::Weight, 1., 0.),
            apply("add", "delta", eye, Blend::Add),
            mul,
        ])
    });
    let values = PreviewValues::from([(eye.clone(), 0.4)]);
    assert_eq!(frame(&doc, values.clone()).parameters[0].value, 0.3);
    let reverse = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::MoveControl {
            id: "mul".into(),
            before: Some("add".into()),
        })
    });
    assert_eq!(frame(&reverse, values.clone()).parameters[0].value, 0.4);
    let doc = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::RemoveControl { id: "add".into() })
    });
    let bytes = upgrade(&doc, &loaded.resources);
    let doc = load_native_with_resources(&bytes).unwrap().document;
    let mut play = MotionPreview::new(&doc);
    play.set_base_parameter(eye, 0.4).unwrap();
    play.set_base_parameter(smile, 0.5).unwrap();
    for t in [1., 2., 1.] {
        let snapshot = play.seek(t).unwrap();
        assert_eq!(snapshot.parameters[eye], 0.3);
        for _ in 0..2 {
            assert_eq!(play.evaluate_drawables().unwrap().parameters[0].value, 0.3);
        }
    }
    let mut edit = MotionEditingPreview::new(&doc);
    for (t, expected) in [(0., 0.5), (1., 0.), (40. / 30., 0.5)] {
        assert_eq!(
            edit.sample(Some(HAPPY), t).unwrap().parameters[eye],
            expected
        );
        assert_eq!(
            edit.evaluate_drawables().unwrap().parameters[0].value,
            expected
        );
    }
    let mut b = doc.builder();
    let err = b
        .edit_function_batch(vec![
            scalar("back", eye, Unit::Control, 0., 1.),
            apply("loop", "back", smile, Blend::Overwrite),
        ])
        .and_then(|_| b.freeze().map(|_| ()))
        .unwrap_err();
    assert_eq!(err.code, "CONTROL_CYCLE");
    assert!(
        err.message.contains(eye) && err.message.contains(smile),
        "{err:?}"
    );
    assert_eq!(frame(&doc, values).parameters[0].value, 0.2);
}

const JOY: &[u8] = include_bytes!("../../../../fixtures/function/controls/joy-v53.zipzi");
const JOY_ID: &str = "55000000-0000-4000-8000-000000000001";

#[test]
fn loading_restores_locked_links_and_subsequent_edits_respect_the_lock() {
    let loaded = load_native_with_resources(JOY).unwrap();
    let mut editor = loaded.document.editor_state().clone();
    let eye = loaded.document.parameter_by_runtime_id("EyeOpen").unwrap();
    editor.objects.entry(eye.id.clone()).or_default().locked = true;
    let locked = prepare(&loaded.document, |b| b.set_editor_state(editor));
    let bytes = native_bytes_with_resources(&locked, &loaded.resources);
    let reopened = load_native(&bytes).unwrap();
    assert_eq!(
        reopened.function_data().unwrap(),
        locked.function_data().unwrap()
    );
    let mut draft = reopened.builder();
    let result = draft.edit_function(FunctionEdit::RemoveControl {
        id: "apply-NarrowEyes".into(),
    });
    assert_eq!(
        result
            .and_then(|_| draft.freeze().map(|_| ()))
            .unwrap_err()
            .code,
        "OBJECT_LOCKED"
    );
}

#[test]
fn joy_chain_is_topological_and_new_eye_binding_automatically_follows() {
    let loaded = load_native_with_resources(JOY).unwrap();
    let base = &loaded.document;
    let eye = &base.parameter_order()[0];
    let smile = &base.parameter_order()[1];
    let lashes = "55000000-0000-4000-8000-000000000002";
    let binding = "55000000-0000-4000-8000-000000000003";
    let doc = prepare(base, |b| {
        let mut grid = base
            .binding_order()
            .iter()
            .map(|id| base.binding(id).unwrap())
            .find(|g| g.axes.len() == 1 && g.axes[0].parameter_id == *eye)
            .unwrap()
            .clone();
        let mut mesh = base.mesh(&grid.mesh_id).unwrap().clone();
        mesh.id = lashes.into();
        mesh.runtime_id = lashes.into();
        mesh.name = "Lashes".into();
        b.create_mesh(mesh)?;
        grid.id = binding.into();
        grid.mesh_id = lashes.into();
        grid.axes[0].id.clear();
        grid.axes[0].samples.clear();
        for k in &mut grid.keyforms {
            k.samples.clear();
        }
        b.canonicalize_binding(&mut grid)?;
        b.create_binding(grid)
    });
    let program = doc.function_snapshot().unwrap();
    let outputs: Vec<_> = doc
        .binding_order()
        .iter()
        .filter(|id| {
            doc.binding(id)
                .unwrap()
                .axes
                .iter()
                .any(|a| a.parameter_id == *eye)
        })
        .cloned()
        .collect();
    assert_eq!(outputs.len(), 7);
    let restored = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::RemoveControl {
            id: "apply-NarrowEyes".into(),
        })
    });
    for (joy, s, e, expected_s, expected_e) in [
        (0., 0., 1., 0., 1.),
        (1., 0., 1., 0.8, 0.6),
        (1., 0., 0.5, 0.8, 0.3),
        (1., 0., 0., 0.8, 0.),
        (1., 0.4, 1., 1., 0.5),
    ] {
        let mut args =
            Arguments::from([(JOY_ID.into(), joy), (smile.clone(), s), (eye.clone(), e)]);
        let inputs: PreviewValues = args.clone().into_iter().collect();
        let resolved = program.apply_controls(&mut args).unwrap();
        assert_eq!((args[smile], args[eye]), (expected_s, expected_e));
        assert_eq!(
            resolved.contributions[0].source.path,
            ["use-HappyFace", "delta"]
        );
        assert_eq!(
            resolved.contributions[1].source.path,
            ["use-NarrowEyes", "gain"]
        );
        let result = program.control_outputs(&args, &outputs, &resolved).unwrap();
        assert!(result
            .values()
            .all(|s| s.arguments.values().any(|x| *x == expected_e)));
        let a = frame(&doc, inputs.clone());
        let expected = frame(
            &restored,
            PreviewValues::from([(eye.clone(), expected_e), (smile.clone(), expected_s)]),
        );
        assert_eq!(a.drawables, expected.drawables);
        assert_eq!(frame(&restored, inputs).parameters[0].value, e);
    }
    let mut preview = MotionPreview::new(&doc);
    preview.set_base_parameter(JOY_ID, 1.).unwrap();
    for t in [0., 1., 2., 1., 0.] {
        assert_eq!(preview.seek(t).unwrap().parameters[eye], 0.6);
        assert_eq!(
            preview.evaluate_drawables().unwrap().parameters[0].value,
            0.6
        );
    }
    let err = doc.check_flat_export(Some(CHARACTER_INSTANCE)).unwrap_err();
    assert!(err.message.contains("use-NarrowEyes") && err.message.contains(eye));
}

#[test]
fn rewiring_or_removing_one_reader_preserves_the_shared_export() {
    let loaded = load_native_with_resources(CAT).unwrap();
    let base = &loaded.document;
    let eye = &base.parameter_order()[0];
    let smile = &base.parameter_order()[1];
    let doc = prepare(base, |b| {
        b.edit_function_batch(vec![
            scalar("map", smile, Unit::Control, 0., 0.125),
            scalar("other", smile, Unit::Control, 0., 0.5),
            apply("first", "map", eye, Blend::Add),
        ])
    });
    let shared = prepare(&doc, |b| {
        b.edit_functions(|g, _| {
            let apps = &mut g
                .instances
                .get_mut(CHARACTER_INSTANCE)
                .unwrap()
                .applications;
            let mut second = apps.iter().find(|a| a.id == "first").unwrap().clone();
            second.id = "second".into();
            apps.push(second);
            Ok(())
        })
    });
    let value = |doc: &DocumentState| {
        frame(doc, PreviewValues::from([(eye.clone(), 0.)])).parameters[0].value
    };
    assert_eq!(value(&shared), 0.25);
    let mut half = apply("first", "map", eye, Blend::Add);
    let FunctionEdit::ApplyControl { weight, .. } = &mut half else {
        unreachable!()
    };
    *weight = FunctionValue::Constant {
        unit: Unit::Weight,
        value: 0.5,
    };
    let weighted = prepare(&shared, |b| b.edit_function(half));
    assert_eq!(value(&weighted), 0.1875);
    assert!(weighted
        .function_applications(CHARACTER_INSTANCE)
        .filter(|app| matches!(app.id.as_str(), "first" | "second"))
        .all(|app| app.output_id == "first"));
    let single = prepare(&shared, |b| {
        b.edit_function(FunctionEdit::RemoveControl { id: "first".into() })
    });
    assert_eq!(value(&single), 0.125);
    for source in [&shared, &single] {
        let changed = prepare(source, |b| {
            b.edit_function(apply("first", "other", eye, Blend::Add))
        });
        assert_eq!(value(&changed), 0.625);
        let reopened = load_native(&upgrade(&changed, &loaded.resources)).unwrap();
        assert_eq!(value(&reopened), 0.625);
        let remaining = prepare(&reopened, |b| {
            b.edit_function(FunctionEdit::RemoveControl {
                id: "second".into(),
            })
        });
        assert_eq!(value(&remaining), 0.5);
    }
}

#[test]
fn direct_grids_and_bone_sampling_reject_control_frames_from_a_previous_program() {
    let doc = load_native(JOY).unwrap();
    let mut args = Arguments::from([(JOY_ID.into(), 1.)]);
    let controls = doc.apply_character_controls(&mut args).unwrap().unwrap();
    let changed = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::RemoveControl {
            id: "apply-NarrowEyes".into(),
        })
    });
    let mut frame = DrawableFrame::default();
    let mut evaluator = zipzi_core::FrameEvaluator::default();
    let pose = || zipzi_core::skeleton::RigPoseInput {
        controls: Some(&controls),
        ..Default::default()
    };
    let preview: PreviewValues = args.clone().into_iter().collect();
    assert!(evaluator
        .evaluate_rig(&doc, &preview, pose(), &mut frame)
        .is_ok());
    assert_eq!(frame.parameters[0].value, 0.6);
    assert_eq!(
        evaluator
            .evaluate_rig(&changed, &preview, pose(), &mut frame)
            .code,
        "STALE_CONTROL_FRAME"
    );
    assert_eq!(
        zipzi_core::evaluation::sample_bone_base_with_controls(
            &changed,
            |id| args.get(id).copied(),
            Some(&controls)
        )
        .unwrap_err()
        .code,
        "STALE_CONTROL_FRAME"
    );
    assert_eq!(
        changed
            .function_program()
            .unwrap()
            .control_outputs(&args, &[], &controls)
            .unwrap_err()
            .code,
        "STALE_CONTROL_FRAME"
    );
}

#[test]
fn changing_axis_metadata_keeps_local_keys_editable() {
    let base = load_native(CAT).unwrap();
    let eye = &base.parameter_order()[0];
    let smile = &base.parameter_order()[1];
    let doc = prepare(&base, |b| {
        b.edit_function_batch(vec![
            scalar("map", smile, Unit::Control, 0., 0.),
            apply("link", "map", eye, Blend::Overwrite),
        ])
    });
    let updated = prepare(&doc, |b| {
        let mut p = doc.parameter(smile).unwrap().clone();
        p.default_value = 0.3;
        p.decimal_places = 3;
        b.replace_parameter(p)
    });
    let keyed = prepare(&updated, |b| {
        b.edit_function(scalar("map", smile, Unit::Control, 0.5, 0.2))
    });
    assert_eq!(
        frame(&keyed, PreviewValues::from([(smile.clone(), 0.5)])).parameters[0].value,
        0.2
    );
    for (axis, unit) in [(eye, Unit::Control), (smile, Unit::Weight)] {
        assert_eq!(
            keyed
                .builder()
                .edit_function(scalar("map", axis, unit, 0.5, 0.1))
                .unwrap_err()
                .code,
            "STALE_FUNCTION_SOURCE"
        );
    }
}

#[test]
fn disconnect_releases_unused_curve_and_weight_calls_but_keeps_definitions() {
    let loaded = load_native_with_resources(CAT).unwrap();
    let base = &loaded.document;
    let eye = &base.parameter_order()[0];
    let axis = "55000000-0000-4000-8000-000000001110";
    let mut link = apply("link", "map", eye, Blend::Overwrite);
    let FunctionEdit::ApplyControl { weight, .. } = &mut link else {
        unreachable!()
    };
    *weight = FunctionValue::Output {
        call: "weight".into(),
        output: "value".into(),
    };
    let doc = prepare(base, |b| {
        b.create_parameter(zipzi_core::Parameter {
            id: axis.into(),
            name: "Extra".into(),
            runtime_id: "Extra".into(),
            maximum: 1.,
            ..Default::default()
        })?;
        b.edit_function_batch(vec![
            scalar("map", axis, Unit::Control, 0., 0.5),
            scalar("weight", axis, Unit::Weight, 0., 1.),
            link.clone(),
        ])
    });
    let definitions: Vec<_> = doc
        .function_calls(CHARACTER_INSTANCE)
        .filter(|c| matches!(c.id.as_str(), "map" | "weight"))
        .map(|c| c.function_id.clone())
        .collect();
    assert_eq!(definitions.len(), 2);
    let remove = FunctionEdit::RemoveControl { id: "link".into() };
    let reconnected = prepare(&doc, |b| b.edit_function_batch(vec![remove.clone(), link]));
    assert_eq!(
        frame(&reconnected, Default::default()).parameters[0].value,
        0.5
    );
    for edit in [
        remove,
        FunctionEdit::RemoveCall {
            owner: CHARACTER_INSTANCE.into(),
            call: "map".into(),
        },
    ] {
        let detached = prepare(&reconnected, |b| b.edit_function(edit));
        let clean = prepare(&detached, |b| b.remove_parameter(axis));
        let reopened = load_native(&upgrade(&clean, &loaded.resources)).unwrap();
        let data = reopened.function_data().unwrap();
        for id in &definitions {
            assert_eq!(
                doc.function_definition(id),
                reopened.function_definition(id)
            );
            assert!(data.function_references(id).is_empty());
        }
    }
}

#[test]
fn weight_cycles_units_and_nonfinite_values_are_rejected() {
    let base = load_native(CAT).unwrap();
    let eye = &base.parameter_order()[0];
    let smile = &base.parameter_order()[1];
    let mut app = apply("write", "value", eye, Blend::Overwrite);
    let FunctionEdit::ApplyControl { weight, .. } = &mut app else {
        unreachable!()
    };
    *weight = FunctionValue::Output {
        call: "weight".into(),
        output: "value".into(),
    };
    for (axis, unit, code) in [
        (eye, Unit::Weight, "CONTROL_CYCLE"),
        (smile, Unit::Control, "INVALID_CONTROL_WEIGHT"),
    ] {
        let mut b = base.builder();
        let error = b
            .edit_function_batch(vec![
                scalar("value", smile, Unit::Control, 0., 0.5),
                scalar("weight", axis, unit, 0., 1.),
                app.clone(),
            ])
            .and_then(|_| b.freeze().map(|_| ()))
            .unwrap_err();
        assert_eq!(error.code, code);
    }
    let mut b = base.builder();
    assert!(b
        .edit_function_batch(vec![
            scalar("not-ratio", smile, Unit::Control, 0., 0.5),
            apply("write", "not-ratio", eye, Blend::Multiply)
        ])
        .and_then(|_| b.freeze().map(|_| ()))
        .is_err());
    let mut b = base.builder();
    assert!(b
        .edit_function(scalar("invalid", smile, Unit::Control, 0., f32::NAN))
        .is_err());
}

#[test]
fn repeat_and_sparse_controls_use_the_actual_sample_coordinate() {
    let base = load_native(CAT).unwrap();
    let eye = &base.parameter_order()[0];
    let smile = &base.parameter_order()[1];
    let mut change = apply("link", "source", eye, Blend::Add);
    let FunctionEdit::ApplyControl { weight, .. } = &mut change else {
        unreachable!()
    };
    *weight = FunctionValue::Output {
        call: "w".into(),
        output: "value".into(),
    };
    let doc = prepare(&base, |b| {
        let mut p = base.parameter(eye).unwrap().clone();
        p.repeat = true;
        p.default_value = 0.;
        b.replace_parameter(p)?;
        b.edit_function_batch(vec![
            scalar("source", smile, Unit::Control, 0.25, 0.5),
            scalar("w", smile, Unit::Weight, 0.5, 1.),
            change,
        ])
    });
    let mut workspace = ControlWorkspace::default();
    let mut compact = None;
    for (s, want) in [(0., 0.75), (0.4, 0.75), (0.5, 0.25), (0., 0.75)] {
        let mut values = Arguments::from([(eye.clone(), 0.75), (smile.clone(), s)]);
        let mut playback = values.clone();
        workspace
            .advance(doc.function_program().unwrap(), &mut playback, &mut compact)
            .unwrap();
        let controls = doc.apply_character_controls(&mut values).unwrap().unwrap();
        assert_eq!(playback, values);
        let contribution = &controls.contributions[0];
        assert_eq!(contribution.source.scalar().is_some(), s >= 0.25);
        assert_eq!(contribution.weight.is_some(), s >= 0.5);
        assert_eq!(contribution.weight_source.as_ref().unwrap().path, ["w"]);
        assert_eq!(values[eye], want);
    }
}

const SLIDER: &str = "55000000-0000-4000-8000-0000000000ff";

fn manual_slider(target: &str, time: f32) -> zipzi_core::skeleton::RigConstraint {
    use zipzi_core::skeleton::{
        ConstraintChannel as C, ConstraintKind, RigConstraint, SliderSource,
    };
    RigConstraint {
        id: SLIDER.into(),
        name: "Sample motion".into(),
        target: target.into(),
        bones: vec![],
        kind: ConstraintKind::Slider {
            source: SliderSource::Manual,
            looping: false,
            additive: false,
        },
        setup: std::collections::BTreeMap::from([(C::Time, time), (C::Mix, 1.)]),
        globals: vec![],
        skin_required: false,
        legacy_spine_42: false,
    }
}

#[test]
fn slider_with_a_direct_control_and_nested_lid_uses_only_the_nested_lid() {
    let loaded = load_native_with_resources(CAT).unwrap();
    let base = &loaded.document;
    let mut clip = base.motion(HAPPY).unwrap().clone();
    let mut track = base.motion(BLINK).unwrap().tracks[0].clone();
    track.id = "55000000-0000-4000-8000-000000000100".into();
    track.initial.id = "55000000-0000-4000-8000-000000000101".into();
    track.segments = Default::default();
    track.target = zipzi_core::document::MotionTrackTarget::Property {
        key: zipzi_core::function::PropertyKey::Parameter {
            parameter: base.parameter_order()[1].clone(),
        },
    };
    clip.tracks.push(track);
    clip.track_order.clear();
    let mixed = prepare(base, |b| b.replace_authored_motion(clip.clone()));
    let doc = prepare(&mixed, |b| {
        b.create_skeletal_constraint(manual_slider(HAPPY, 1.))
    });
    let reopened = load_native(&upgrade(&doc, &loaded.resources)).unwrap();
    for d in [&doc, &reopened] {
        let program = d.function_snapshot().unwrap();
        assert_eq!(
            program.instances()[&slider_instance(SLIDER)]
                .applications
                .len(),
            1
        );
        let world = d.prepared_rig().unwrap().unwrap().setup_worlds()[0];
        assert!((world.x_axis[1].atan2(world.x_axis[0]).to_degrees() - 18.).abs() < 1e-4);
        assert_eq!(frame(d, Default::default()).parameters[1].value, 0.);
    }

    // The same direct track without the nested call has no skeletal output.
    clip.id = "55000000-0000-4000-8000-000000000102".into();
    clip.name = "Control only".into();
    let slider = manual_slider(&clip.id, 1.);
    let direct = prepare(base, |b| b.create_authored_motion(clip));
    let mut b = direct.builder();
    let err = b
        .create_skeletal_constraint(slider)
        .and_then(|_| b.freeze().map(|_| ()))
        .unwrap_err();
    assert_eq!(err.code, "UNSUPPORTED_SLIDER_TARGET");
}

#[test]
fn the_same_blink_called_by_a_slider_only_applies_its_lid_track() {
    let loaded = load_native_with_resources(CAT).unwrap();
    let doc = prepare(&loaded.document, |b| {
        b.create_skeletal_constraint(manual_slider(BLINK, 1. / 6.))
    });
    let check = |doc: &DocumentState| {
        let p = doc.function_snapshot().unwrap();
        let inst = &p.instances()[&slider_instance(SLIDER)];
        assert_eq!(inst.applications.len(), 1);
        let results = p
            .sample(
                &inst.function_id,
                &Arguments::from([("time".into(), 1. / 6.)]),
            )
            .unwrap();
        assert_eq!(results[&inst.applications[0].output_id].scalar(), Some(9.));
        let world = doc.prepared_rig().unwrap().unwrap().setup_worlds()[0];
        assert!(
            (world.x_axis[1].atan2(world.x_axis[0]).to_degrees().abs() - 9.).abs() < 1e-4,
            "{world:?}"
        );
        assert_eq!(frame(doc, Default::default()).parameters[0].value, 1.);
    };
    check(&doc);
    check(&load_native(&upgrade(&doc, &loaded.resources)).unwrap());
}

#[test]
fn a_local_mapping_only_changes_the_two_extracted_eyes() {
    let base = load_native(CAT).unwrap();
    let eye = &base.parameter_order()[0];
    let smile = &base.parameter_order()[1];
    let grids: Vec<_> = base
        .binding_order()
        .iter()
        .filter(|id| {
            base.binding(id)
                .unwrap()
                .axes
                .iter()
                .any(|a| a.parameter_id == *eye)
        })
        .cloned()
        .collect();
    assert_eq!(grids.len(), 6);
    let doc = prepare(&base, |b| {
        b.edit_function_batch(vec![
            FunctionEdit::ExtractMeshes {
                definition: "eyes".into(),
                name: "Eyes".into(),
                call: "local".into(),
                bindings: grids[..2].to_vec(),
            },
            scalar("invert", smile, Unit::Control, 0., 1.),
            scalar("invert", smile, Unit::Control, 1., 0.),
            FunctionEdit::SetArgument {
                owner: CHARACTER_INSTANCE.into(),
                call: "local".into(),
                argument: FunctionArgument {
                    port: eye.clone(),
                    value: FunctionValue::Output {
                        call: "invert".into(),
                        output: "value".into(),
                    },
                },
            },
        ])
    });
    let program = doc.function_snapshot().unwrap();
    let mut args = Arguments::from([(smile.clone(), 0.5), (eye.clone(), 1.)]);
    let frame_data = program.apply_controls(&mut args).unwrap();
    assert!(frame_data.contributions.is_empty());
    let samples = program.control_outputs(&args, &grids, &frame_data).unwrap();
    let f = frame(&doc, args.clone().into_iter().collect());
    assert_eq!(f.parameters[0].value, 1.);
    for (i, g) in grids.iter().enumerate() {
        let target = &base.binding(g).unwrap().mesh_id;
        let expected = if i < 2 { 0.5 } else { 1. };
        assert_eq!(samples[g].arguments.values().next(), Some(&expected));
        let reference = frame(
            &base,
            PreviewValues::from([(smile.clone(), 0.5), (eye.clone(), expected)]),
        );
        assert_eq!(
            f.drawables.iter().find(|d| &d.id == target).unwrap(),
            reference
                .drawables
                .iter()
                .find(|d| &d.id == target)
                .unwrap()
        );
    }
}
