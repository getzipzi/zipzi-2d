//! Character input migration from v48 and isolated tests of Function composition.
#[path = "function_bindings/fixture.rs"]
mod fixture;
mod support;

use fixture::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use zipzi_animation::{sample_motion_curve, CompiledCurve};
use zipzi_core::{
    function::*, state::ConversionControl, BindingSample, DrawableFrame, PreviewValues,
};

fn id(n: u128) -> String {
    uuid::Uuid::from_u128(n).to_string()
}

fn error(doc: &Document) -> String {
    doc.plan().err().expect("expected validation failure").code
}

#[test]
fn editing_character_input_upgrades_the_v48_wire_and_keeps_old_references() {
    let loaded = support::load_native_with_resources(BLINK).unwrap();
    let old = &loaded.document;
    let id = &old.parameter_order()[0];
    let mut parameter = old.parameter(id).unwrap().clone();
    parameter.name = "Open".into();
    parameter.runtime_id = "EyeOpenRenamed".into();
    parameter.decimal_places = 7;
    parameter.default_value = 0.125;
    let edited = support::prepare(old, |b| b.replace_parameter(parameter.clone()));
    let bytes = support::native_bytes_with_resources(&edited, &loaded.resources);
    let wire = support::project_json(&bytes);
    assert_eq!(
        wire["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    assert!(wire["document"].get("parameters").is_none());
    assert!(wire["document"].get("character_inputs").is_none());
    let graph = &wire["document"]["function_graph"];
    let (input, driver) = edited.character_input(id).unwrap();
    assert_eq!(
        graph["functions"]["character"]["inputs"],
        serde_json::json!([input])
    );
    assert_eq!(
        graph["instances"]["character"]["drivers"][id],
        serde_json::json!(driver)
    );

    let reopened = support::load_native(&bytes).unwrap();
    assert_eq!(reopened.character_input(id), edited.character_input(id));
    assert_eq!(
        reopened.parameter_by_runtime_id("EyeOpenRenamed"),
        Some(&parameter)
    );
    assert!(reopened.parameter_by_runtime_id("EyeOpen").is_none());
    assert_eq!(old.parameter_by_runtime_id("EyeOpen").unwrap().id, *id);
    for binding in old.binding_order() {
        assert_eq!(reopened.binding(binding), old.binding(binding));
    }
    for motion in old.motion_order() {
        assert_eq!(reopened.motion(motion), old.motion(motion));
    }
}

#[test]
fn two_motion_instances_share_one_curve_until_one_call_is_detached() {
    let mut doc = example().roundtrip();
    let outputs = |d: &Document| {
        let plan = d.plan().unwrap();
        [IDLE, HAPPY].map(|id| *pose(&plan, id, 0.5).values().next().unwrap())
    };
    let set_initial = |doc: &mut Document, instance: &str, value| {
        let source = doc.plan().unwrap().applications(instance).unwrap()[0]
            .source_id
            .to_owned();
        let FunctionDef::Curve(curve) = doc.function_graph.functions.get_mut(&source).unwrap()
        else {
            unreachable!()
        };
        curve.initial.value = value;
    };
    assert_eq!(outputs(&doc), [0.5, 0.5]);
    assert!(pose(&doc.plan().unwrap(), "empty-instance", 0.5).is_empty());
    set_initial(&mut doc, IDLE, 0.5);
    let mut doc = doc.roundtrip();
    assert_eq!(outputs(&doc), [0.75, 0.75]);
    assert_ne!(
        doc.function_graph.functions["unused"],
        doc.function_graph.functions["blink"]
    );

    let detached = doc.function_graph.functions["blink"].clone();
    doc.function_graph.functions.insert("copy".into(), detached);
    doc.composite("happy").calls[0].function_id = "copy".into();
    let mut doc = doc.roundtrip();
    set_initial(&mut doc, HAPPY, 0.);
    assert_eq!(outputs(&doc.roundtrip()), [0.75, 0.5]);
}

#[test]
fn blink_matches_v48_motion_and_both_meshes_after_reopen() {
    let old = support::load_native(BLINK).unwrap();
    let doc = from_blink(&old).roundtrip();
    let clip = old.motion(&old.motion_order()[0]).unwrap();
    let curve = CompiledCurve::from_track(&clip.tracks[0], clip.fps);
    let parameter = old.parameter(&old.parameter_order()[0]).unwrap();
    let actor = &doc.function_graph.instances[ACTOR];
    let FunctionDef::Composite(character) = &doc.function_graph.functions[CHARACTER] else {
        unreachable!()
    };
    assert_eq!(
        character.inputs[0]
            .parameter(&actor.drivers[&parameter.id])
            .as_ref(),
        Some(parameter)
    );
    let plan = doc.plan().unwrap();
    let mut frame = DrawableFrame::default();
    for tick in 0..=60 {
        let time = tick as f32 / 30.;
        let expected = sample_motion_curve(&curve, time, clip.restricted_beziers);
        let preview = pose(&plan, IDLE, time);
        assert_eq!(preview[&parameter.id], expected);
        assert!(zipzi_core::evaluate_frame(&old, &preview, &mut frame).is_ok());
        for mesh in &doc.meshes {
            let original = frame.drawables.iter().find(|d| d.id == mesh.id).unwrap();
            let result = mesh_grid(&plan, mesh).sample(&preview).unwrap();
            assert_eq!(result.positions, original.positions);
            assert_eq!(result.appearance.opacity, original.opacity);
            assert_eq!(result.appearance.multiply, original.multiply_color[..3]);
            assert_eq!(result.appearance.screen, original.screen_color[..3]);
            assert_eq!(result.draw_order, original.draw_order as f32);
            assert_eq!(result.enabled, original.enabled);
        }
    }
}

#[test]
fn inserting_an_interpolated_shape_preserves_motion_and_the_other_mesh() {
    let mut doc = example().roundtrip();
    let plan = doc.plan().unwrap();
    let preview = pose(&plan, IDLE, 0.5);
    let source = plan.applications(ACTOR).unwrap()[0].source_id.to_owned();
    let FunctionDef::Table(grid) = &doc.function_graph.functions[&source] else {
        unreachable!()
    };
    let axis = grid.axes[0].id.clone();
    let lid = mesh_grid(&plan, &doc.meshes[0]);
    let original = lid.sample(&preview).unwrap();
    let lash = mesh_grid(&plan, &doc.meshes[1]).sample(&preview).unwrap();
    assert_eq!(original.appearance.opacity, 0.5);
    assert!(lid.locate(&preview).unwrap().is_none());
    let sample = BindingSample {
        id: id(700),
        value: 0.5,
    };
    let cancelled = ConversionControl::default();
    cancelled.cancel();
    assert!(lid
        .insert_sample(&axis, sample.clone(), Default::default(), &cancelled)
        .is_err());
    let inserted = lid
        .insert_sample(
            &axis,
            sample.clone(),
            Default::default(),
            &Default::default(),
        )
        .unwrap();
    assert_eq!(
        GridLayout::new(&inserted.axes).address(1).unwrap()[&axis],
        sample.id
    );
    *doc.grid(&source) = inserted;
    let plan = doc.plan().unwrap();
    let lid = mesh_grid(&plan, &doc.meshes[0]);
    assert_eq!(lid.sample(&preview).unwrap(), original);
    let address = lid.locate(&preview).unwrap().unwrap();
    assert_eq!(address.samples[&axis], sample.id);
    set_table_scalar(doc.grid(&source), "opacity", &address.samples, 0.2).unwrap();
    let doc = doc.roundtrip();
    let plan = doc.plan().unwrap();
    assert_eq!(pose(&plan, HAPPY, 0.5), preview);
    let lid = mesh_grid(&plan, &doc.meshes[0]);
    assert_eq!(lid.locate(&preview).unwrap(), Some(address));
    assert_eq!(lid.sample(&preview).unwrap().appearance.opacity, 0.2);
    assert_eq!(
        mesh_grid(&plan, &doc.meshes[1]).sample(&preview).unwrap(),
        lash
    );
}

#[test]
fn two_axis_address_survives_reordering_and_rejects_a_deleted_sample() {
    let mut doc = example();
    let source = doc.plan().unwrap().applications(ACTOR).unwrap()[0]
        .source_id
        .to_owned();
    let actor = doc.composite(CHARACTER);
    let x = actor.inputs[0].id.clone();
    let mut y = actor.inputs[0].clone();
    y.id = id(200);
    y.name = "Y".into();
    actor.inputs.push(y.clone());
    actor.calls[0]
        .arguments
        .insert(id(201), y.id.clone().into());
    doc.function_graph
        .instances
        .get_mut(ACTOR)
        .unwrap()
        .drivers
        .insert(
            y.id.clone(),
            Driver::Control {
                runtime_id: "Y".into(),
                classification: zipzi_core::ParameterKind::Normal,
            },
        );
    let grid = doc.grid(&source);
    let x_axis = grid.axes[0].id.clone();
    let rows = vec![
        BindingSample {
            id: id(202),
            value: 0.,
        },
        BindingSample {
            id: id(203),
            value: 1.,
        },
    ];
    for col in grid.outputs.values_mut() {
        match col {
            Column::Scalar { values, .. } => Arc::make_mut(values).extend_from_within(..),
            Column::OptionalOrder { values } => Arc::make_mut(values).extend_from_within(..),
            Column::Positions { values, .. } => {
                let vs = Arc::make_mut(values);
                for i in 0..vs.len() {
                    let mut pos = (*vs[i]).clone();
                    pos[0].y += 10.;
                    vs.push(Arc::new(pos));
                }
            }
            _ => unreachable!(),
        }
    }
    Arc::make_mut(&mut grid.axes).push(GridAxis {
        unassigned: false,
        id: id(201),
        samples: rows,
    });
    let mut doc = doc.roundtrip();
    let pose = PreviewValues::from([(x, 1.), (y.id, 0.)]);
    let plan = doc.plan().unwrap();
    let lid = mesh_grid(&plan, &doc.meshes[0]);
    let point = lid.locate(&pose).unwrap().unwrap();
    let old = lid.sample(&pose).unwrap();
    let reordered = lid
        .reorder_axes(
            vec![id(201), x_axis],
            Default::default(),
            &Default::default(),
        )
        .unwrap();
    *doc.grid(&source) = reordered;
    let mut doc = doc.roundtrip();
    let plan = doc.plan().unwrap();
    let lid = mesh_grid(&plan, &doc.meshes[0]);
    assert_eq!(lid.sample(&pose).unwrap(), old);
    assert_eq!(lid.locate(&pose).unwrap(), Some(point.clone()));
    let grid = doc.grid(&source);
    assert_eq!(point.samples[&grid.axes[0].id], id(202));
    set_table_scalar(grid, "opacity", &point.samples, 0.35).unwrap();
    let Column::Scalar { values, .. } = &grid.outputs["opacity"] else {
        unreachable!()
    };
    assert_eq!(values[2], 0.35);
    Arc::make_mut(&mut grid.axes)[0].samples[0].id = id(999);
    let doc = doc.roundtrip();
    assert_eq!(
        point.resolve_slot(&doc.function_graph).unwrap_err().code,
        "MISSING_SAMPLE"
    );
}

#[test]
fn nested_calls_route_by_port_identity_and_keep_unused_controls() {
    let mut doc = example();
    let mut child = doc.composite(CHARACTER).clone();
    let eye = child.inputs[0].id.clone();
    child.inputs[0].id = "local-eye".into();
    for call in &mut child.calls {
        *call.arguments.values_mut().next().unwrap() = "local-eye".into();
    }
    doc.function_graph
        .functions
        .insert("face".into(), FunctionDef::Composite(child));
    let actor = doc.composite(CHARACTER);
    actor.calls = vec![Call {
        weights: None,
        id: "face-call".into(),
        function_id: "face".into(),
        arguments: BTreeMap::from([("local-eye".into(), eye.clone().into())]),
    }];
    for output in &mut actor.outputs {
        output.call_id = "face-call".into();
        output.output_id.clone_from(&output.id);
    }
    let mut spare = actor.inputs[0].clone();
    spare.id = id(300);
    spare.name = "Unbound".into();
    actor.inputs.insert(0, spare.clone());
    doc.function_graph
        .instances
        .get_mut(ACTOR)
        .unwrap()
        .drivers
        .insert(
            spare.id.clone(),
            Driver::Control {
                runtime_id: "Spare".into(),
                classification: zipzi_core::ParameterKind::BlendShape,
            },
        );
    let mut doc = doc.roundtrip();
    let plan = doc.plan().unwrap();
    let preview = PreviewValues::from([(eye, 0.25), (spare.id.clone(), 0.9)]);
    for mesh in &doc.meshes {
        assert_eq!(
            mesh_grid(&plan, mesh)
                .sample(&preview)
                .unwrap()
                .appearance
                .opacity,
            0.75
        );
    }
    // All ports and motion targets survive disconnecting the last shape.
    doc.composite(CHARACTER).calls.clear();
    doc.composite(CHARACTER).outputs.clear();
    doc.function_graph
        .instances
        .get_mut(ACTOR)
        .unwrap()
        .applications
        .clear();
    let mut doc = doc.roundtrip();
    assert_eq!(doc.composite(CHARACTER).inputs[0], spare);
    assert!(doc.plan().unwrap().applications(ACTOR).unwrap().is_empty());
}

#[test]
fn bad_domains_and_dangling_connections_are_rejected_before_sampling() {
    let original = example();
    use zipzi_core::document::MotionCurve;
    let interval = |duration: f32, kind| {
        let mut doc = original.clone();
        let FunctionDef::Curve(curve) = doc.function_graph.functions.get_mut("unused").unwrap()
        else {
            unreachable!()
        };
        let segment = &mut Arc::make_mut(&mut curve.segments)[0];
        segment.end.time = curve.initial.time + duration;
        segment.curve = kind;
        doc
    };
    // Sparse motion intervals can share a timestamp. Automatic tangents
    // require a strictly positive interval even on an unused curve.
    interval(0., MotionCurve::Linear {}).plan().unwrap();
    assert_eq!(
        error(&interval(-1., MotionCurve::Linear {})),
        "INVALID_MOTION_POINT"
    );
    assert_eq!(
        error(&interval(0., MotionCurve::AutoSmooth {})),
        "INVALID_MOTION_POINT"
    );
    // Every user of a shared curve must admit its last key.
    let mut doc = original.clone();
    let Domain::Seconds { duration, .. } = &mut doc.composite("happy").inputs[0].domain else {
        unreachable!()
    };
    *duration = 0.25;
    assert_eq!(error(&doc), "INVALID_MOTION_POINT");
    let mut doc = original.clone();
    let Domain::Control(ControlDomain {
        maximum,
        default_value,
        ..
    }) = &mut doc.composite(CHARACTER).inputs[0].domain
    else {
        unreachable!()
    };
    *maximum = 0.5;
    *default_value = 0.25;
    assert_eq!(error(&doc), "INVALID_KEYS");
    let mut doc = original.clone();
    doc.composite("idle").outputs[0].output_id = "missing".into();
    assert_eq!(error(&doc), "MISSING_FUNCTION_OUTPUT");
    let mut doc = original;
    doc.composite(CHARACTER).calls[0].arguments.clear();
    assert_eq!(error(&doc), "MISSING_FUNCTION_INPUT");
}

#[test]
fn rejects_invalid_calls_even_outside_the_motion_library() {
    let mut doc = example();
    doc.motion_instances.retain(|id| id != IDLE);
    doc.function_graph.instances.remove(IDLE);
    doc.composite("idle").calls[0].function_id = "missing".into();
    assert_eq!(error(&doc), "MISSING_FUNCTION");
    let input = doc.composite(CHARACTER).inputs[0].id.clone();
    let call = &mut doc.composite("idle").calls[0];
    call.function_id = CHARACTER.into();
    call.arguments = BTreeMap::from([(input, "time".into())]);
    assert_eq!(error(&doc), "INCOMPATIBLE_FUNCTION_INPUT");
    let call = &mut doc.composite("idle").calls[0];
    call.function_id = "idle".into();
    call.arguments = BTreeMap::from([("time".into(), "time".into())]);
    assert_eq!(error(&doc), "FUNCTION_CYCLE");
}

#[test]
fn grid_validation_rejects_layout_mismatches_and_ambiguous_cells() {
    let original = example();
    let source = original.plan().unwrap().applications(ACTOR).unwrap()[0]
        .source_id
        .to_owned();
    let mut doc = original.clone();
    doc.meshes[0].vertex_ids.swap(0, 1);
    assert_eq!(error(&doc), "INCOMPATIBLE_MESH_LAYOUT");
    let mut doc = original.clone();
    Arc::make_mut(&mut doc.grid(&source).axes)[0]
        .samples
        .swap(0, 1);
    assert_eq!(error(&doc), "INVALID_KEYS");
    let mut doc = original.clone();
    let Column::Scalar { values, .. } = doc.grid(&source).outputs.get_mut("opacity").unwrap()
    else {
        unreachable!()
    };
    Arc::make_mut(values).pop();
    assert_eq!(error(&doc), "INVALID_LENGTH");
    let mut doc = original.clone();
    let Column::Positions { values, .. } = doc.grid(&source).outputs.get_mut("positions").unwrap()
    else {
        unreachable!()
    };
    Arc::make_mut(&mut Arc::make_mut(values)[0]).pop();
    assert_eq!(error(&doc), "INVALID_LENGTH");
    let mut doc = original.clone();
    doc.function_graph
        .instances
        .get_mut(IDLE)
        .unwrap()
        .applications[0]
        .target = Target::MeshDomain {
        mesh_id: doc.meshes[0].id.clone(),
    };
    assert_eq!(error(&doc), "INCOMPATIBLE_FUNCTION_TARGET");
}

#[test]
fn legacy_decoder_stops_at_v48_even_for_an_otherwise_valid_legacy_payload() {
    let mut wire = support::project_json(BLINK);
    assert_eq!(wire["format_version"], 48);
    for version in 49..PREVIEW_VERSION {
        wire["format_version"] = version.into();
        let bytes = support::replace_project_json(BLINK, &wire);
        let err = support::load_native(&bytes).unwrap_err();
        assert_eq!(err.code, "UNSUPPORTED_VERSION", "v{version}");
    }
}

#[test]
fn production_reader_rejects_partial_graphs_as_malformed_v53() {
    let err = support::load_native(&example().archive()).unwrap_err();
    assert_eq!(err.code, "INVALID_PROJECT");
}

#[test]
fn part_function_and_appearance_link_in_either_order() {
    let loaded = support::load_native_with_resources(include_bytes!(
        "../../../fixtures/function/legacy/nearby-v48.zipzi"
    ))
    .unwrap();
    let state = support::prepare(&loaded.document, |b| {
        b.create_offscreen(zipzi_core::Offscreen {
            id: id(991),
            runtime_id: "Mapped".into(),
            part_id: id(102),
            part_keyform_indices: vec![-1, 0, 0],
            keyforms: vec![Default::default()],
            ..Default::default()
        })
    });
    let grid = state.part_grid(&state.scene_binding_order()[0]).unwrap();
    let appearance = state.offscreen_function(&id(991)).unwrap();
    let (input, driver) = state.character_input(&state.parameter_order()[0]).unwrap();
    let character = Composite {
        inputs: vec![input.clone()],
        calls: vec![grid.call.clone(), appearance.call.clone()],
        outputs: vec![grid.export(), appearance.export()],
    };
    let instance = Instance {
        mix_modes: Default::default(),
        function_id: "character".into(),
        drivers: BTreeMap::from([(input.id.clone(), driver.clone())]),
        applications: vec![appearance.application.clone(), grid.application.clone()],
    };
    let graph = FunctionGraph {
        functions: BTreeMap::from([
            ("character".into(), FunctionDef::Composite(character)),
            (
                grid.call.function_id.clone(),
                FunctionDef::PartGrid(grid.definition.clone()),
            ),
            (
                appearance.call.function_id.clone(),
                FunctionDef::MappedAppearance(appearance.definition.clone()),
            ),
        ]),
        instances: BTreeMap::from([("actor".into(), instance)]),
    };
    let mut reopened: FunctionGraph =
        serde_json::from_value(serde_json::to_value(&graph).unwrap()).unwrap();
    assert_eq!(reopened, graph);
    let parts = std::slice::from_ref(state.part(&id(102)).unwrap());
    let offscreens = std::slice::from_ref(state.offscreen(&id(991)).unwrap());
    for index in [0, 1] {
        let plan = FunctionPlan::compile_scene(
            &reopened,
            "actor",
            &[],
            SceneTargets {
                parts,
                offscreens,
                ..Default::default()
            },
        )
        .unwrap();
        let apps = plan.applications("actor").unwrap();
        assert!(
            matches!(apps[index].output, BoundOutput::Offscreen(mapping) if mapping == &appearance.definition)
        );
        assert!(
            matches!(&apps[1-index].output, BoundOutput::Scene {samples:zipzi_core::SceneSamples::Part(g), inputs} if *g == grid.definition.table.rows && inputs == &[input])
        );
        reopened
            .instances
            .get_mut("actor")
            .unwrap()
            .applications
            .reverse();
    }
    let FunctionDef::MappedAppearance(mapping) = reopened
        .functions
        .get_mut(&appearance.call.function_id)
        .unwrap()
    else {
        unreachable!()
    };
    mapping.part_keyform_indices.pop();
    assert_eq!(
        FunctionPlan::compile_scene(
            &reopened,
            "actor",
            &[],
            SceneTargets {
                parts,
                offscreens,
                ..Default::default()
            }
        )
        .err()
        .unwrap()
        .code,
        "INVALID_LENGTH"
    );
}

#[test]
fn pending_mesh_axes_keep_their_samples_without_contributing_a_coordinate() {
    let mut doc = example();
    let plan = doc.plan().unwrap();
    let source = plan.applications(ACTOR).unwrap()[0].source_id.to_owned();
    let preview = PreviewValues::default();
    let expected = mesh_grid(&plan, &doc.meshes[0]).sample(&preview).unwrap();
    let point = mesh_grid(&plan, &doc.meshes[0])
        .locate(&preview)
        .unwrap()
        .unwrap();
    Arc::make_mut(&mut doc.grid(&source).axes).insert(
        0,
        GridAxis {
            id: id(311),
            unassigned: true,
            samples: vec![BindingSample {
                id: id(312),
                value: 0.3,
            }],
        },
    );
    let mut doc = doc.roundtrip();
    let plan = doc.plan().unwrap();
    let bound = mesh_grid(&plan, &doc.meshes[0]);
    assert_eq!(bound.sample(&preview).unwrap(), expected);
    assert_eq!(bound.locate(&preview).unwrap().as_ref(), Some(&point));
    let order = vec![point.samples.keys().next().unwrap().clone(), id(311)];
    let sorted = bound
        .reorder_axes(order, Default::default(), &Default::default())
        .unwrap();
    assert!(sorted.axes[1].unassigned);
    *doc.grid(&source) = sorted;
    point.resolve_slot(&doc.function_graph).unwrap();
    let grid = doc.grid(&source);
    Arc::make_mut(&mut grid.axes)[0].unassigned = true;
    for col in grid.outputs.values_mut() {
        match col {
            Column::Scalar { values, .. } => Arc::make_mut(values).clear(),
            Column::OptionalOrder { values } => Arc::make_mut(values).clear(),
            Column::Positions { values, .. } => Arc::make_mut(values).clear(),
            _ => unreachable!(),
        }
    }
    doc.composite(CHARACTER).calls[0].arguments.clear();
    let doc = doc.roundtrip();
    let plan = doc.plan().unwrap();
    let bound = mesh_grid(&plan, &doc.meshes[0]);
    assert_eq!(bound.locate(&preview).unwrap(), None);
    assert_eq!(
        bound.sample(&preview).unwrap().positions,
        doc.meshes[0].base_positions
    );
    assert_eq!(
        point.resolve_slot(&doc.function_graph).unwrap_err().code,
        "INVALID_GRID_ADDRESS"
    );
}

#[test]
fn v48_motion_entries_reopen_with_the_same_time_domain_and_registration_links() {
    let base = support::load_native_with_resources(BLINK).unwrap();
    let clip_id = &base.document.motion_order()[0];
    let original = base.document.motion_source(clip_id).unwrap();
    let mut clip = base.document.motion(clip_id).unwrap().clone();
    clip.duration += 1.;
    clip.fps = 24.;
    clip.looping = true;
    clip.fade_out = Some(0.2);
    let edited = support::prepare(&base.document, |b| b.replace_motion(clip.clone()));
    let saved = support::native_bytes_with_resources(&edited, &base.resources);
    let reopened = support::load_native(&saved).unwrap();
    let source = reopened.motion_source(clip_id).unwrap();
    assert_eq!(source.function_id, original.function_id);
    assert_eq!(source.duration(), original.duration() + 1.);
    assert_eq!(source.fps(), 24.);
    assert!(source.looping());
    assert_eq!(source.fade_out, Some(0.2));
    assert_eq!(source.tracks, original.tracks);
    assert_eq!(Some(source), edited.motion_source(clip_id));
    assert_eq!(reopened.motion(clip_id), Some(&clip));
    for registration in reopened.motion_registrations() {
        assert_eq!(
            reopened.registered_motion_source(&registration.id),
            edited.registered_motion_source(&registration.id)
        );
    }
}

#[test]
fn motion_targets_distinguish_unresolved_imports_from_broken_internal_links() {
    use zipzi_core::document::MotionTrackTarget;
    let mut doc = example();
    let set_channel = |doc: &mut Document, channel| {
        doc.function_graph
            .instances
            .get_mut(IDLE)
            .unwrap()
            .applications[0]
            .target = Target::from_motion(channel);
    };
    set_channel(
        &mut doc,
        MotionTrackTarget::Unresolved {
            category: "PartOpacity".into(),
            runtime_id: "PartEyelid".into(),
        },
    );
    let mut doc = doc.roundtrip();
    set_channel(
        &mut doc,
        MotionTrackTarget::Property {
            key: zipzi_core::function::PropertyKey::PartOpacity {
                part: "missing".into(),
            },
        },
    );
    assert_eq!(error(&doc), "MISSING_PART");
    set_channel(
        &mut doc,
        MotionTrackTarget::Model {
            runtime_id: "".into(),
        },
    );
    assert_eq!(error(&doc), "INVALID_MOTION_TARGET");
}

#[test]
fn typed_timelines_preserve_empty_tracks_and_reject_incompatible_targets() {
    use zipzi_core::skeleton::DrawOrderKey;
    let mut doc = example();
    let set_channel = |doc: &mut Document, channel| {
        doc.function_graph
            .instances
            .get_mut(IDLE)
            .unwrap()
            .applications[0]
            .target = Target::Timeline { channel };
    };
    doc.function_graph.functions.insert(
        "order".into(),
        FunctionDef::Timeline(Timeline::DrawOrder(Default::default())),
    );
    doc.composite("idle").calls[0].function_id = "order".into();
    set_channel(&mut doc, TimelineTarget::DrawOrder);
    let mut doc = doc.roundtrip();
    set_channel(&mut doc, TimelineTarget::Events);
    assert_eq!(error(&doc), "INCOMPATIBLE_FUNCTION_TARGET");
    set_channel(&mut doc, TimelineTarget::DrawOrder);
    doc.function_graph.functions.insert(
        "order".into(),
        FunctionDef::Timeline(Timeline::DrawOrder(
            vec![DrawOrderKey {
                id: id(810),
                time: 0.,
                values: Default::default(),
                mesh_values: BTreeMap::from([("missing".into(), 1)]),
            }]
            .into(),
        )),
    );
    assert_eq!(error(&doc), "INVALID_SKELETAL_CLIP");
}

#[test]
fn function_mix_survives_rename_copy_and_native_reopen() {
    use zipzi_core::state::PropertyHost::*;
    let loaded = support::load_native_with_resources(BLINK).unwrap();
    let old = &loaded.document;
    let id = &old.parameter_order()[0];
    let motion = &old.motion_order()[0];
    assert_eq!(old.function_mix(Motion(motion)), None);
    let mut p = old.parameter(id).unwrap().clone();
    p.name = "Rename".into();
    let edited = support::prepare(old, |b| {
        b.set_function_mix(Parameter(id), Some(MixMode::Multiply))?;
        b.replace_parameter(p.clone())?;
        b.set_function_mix(Motion(motion), Some(MixMode::Additive))
    });
    let bytes = support::native_bytes_with_resources(&edited, &loaded.resources);
    let reopened = support::load_native(&bytes).unwrap();
    assert_eq!(
        reopened.function_mix(Parameter(id)),
        Some(MixMode::Multiply)
    );
    assert_eq!(
        reopened.function_mix(Motion(motion)),
        Some(MixMode::Additive)
    );
    for source in [id, motion] {
        let clipboard = reopened
            .capture_objects(std::slice::from_ref(source))
            .unwrap();
        let mut b = reopened.builder();
        let pasted = b
            .paste_objects(&clipboard, &Default::default(), &Default::default(), "Copy")
            .unwrap();
        let copy = &pasted.copied_ids[source];
        let next = b.freeze().unwrap().state;
        if source == id {
            assert_eq!(next.function_mix(Parameter(copy)), Some(MixMode::Multiply));
        } else {
            assert_eq!(next.function_mix(Motion(copy)), Some(MixMode::Additive));
        }
    }
}
