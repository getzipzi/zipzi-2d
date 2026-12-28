//! Compare public observations of frozen Function projects with independent recordings.
#[path = "../../../fixtures/function/playback/cache.rs"]
mod cache;
#[path = "function_playback/record.rs"]
mod record;
mod support;

use cache::{Schedule, ADD, MOTION, PARAM, Y};
use serde_json::{json, Value};
use support::{load_native_with_resources, native_bytes_with_resources, prepare};
use zipzi_animation::MotionPreview;
use zipzi_core::{function::FunctionEdit, skeleton::ConstraintChannel, state::DocumentState};

fn fixture(file: &str) -> Vec<u8> {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/function/playback");
    std::fs::read(root.join(file)).unwrap()
}

fn edit_add(doc: &DocumentState) -> DocumentState {
    let mut add = doc.expression(ADD).unwrap().clone();
    add.entries[0].value = 0.4;
    prepare(doc, |b| b.replace_expression(add))
}

fn observation(preview: &MotionPreview, input: &str, hair: bool) -> Value {
    let s = preview.snapshot();
    let physics = preview.physics_snapshot();
    let rig = physics.first();
    let frame = preview.evaluate_drawables().unwrap();
    let tip = hair.then(|| frame.drawables[0].positions.last().unwrap());
    assert!(s.active_motions.iter().all(|id| id == MOTION));
    assert!(s.active_expressions.iter().all(|id| id == ADD));
    let clocks: Vec<_> = s
        .motion_positions
        .iter()
        .map(|p| (p.local_time, p.loop_index, p.cycle_origin))
        .collect();
    let opacity: Vec<_> = s.part_opacities.values().collect();
    let out = rig.and_then(|r| {
        r.outputs[0]
            .as_ref()
            .map(|o| (o.raw, o.before, o.after, o.clamped))
    });
    json!([
        s.time,
        s.parameters[input],
        s.parameters[Y],
        clocks,
        s.active_motions.len(),
        s.active_expressions.len(),
        s.fired_events,
        opacity,
        rig.map(|r| &r.inputs),
        rig.map(|r| &r.particles),
        out,
        tip
    ])
}

fn hair_frames(doc: &DocumentState) -> Vec<Value> {
    let mut preview = Schedule::reference().preview(doc);
    let mut no_manual = Schedule {
        manual: None,
        ..Schedule::reference()
    }
    .preview(doc);
    (1..=243)
        .map(|i| {
            let t = i as f32 / 60.;
            let a = preview.advance_to_with_progress(t, |_, _| true).unwrap();
            let b = no_manual.advance_to_with_progress(t, |_, _| true).unwrap();
            assert_eq!(a, b);
            observation(&preview, PARAM, true)
        })
        .collect()
}

fn parameter<'a>(doc: &'a DocumentState, runtime: &str) -> &'a str {
    doc.parameter_order()
        .iter()
        .find(|id| doc.parameter(id).unwrap().runtime_id == runtime)
        .unwrap()
}

fn joy_frames(doc: &DocumentState) -> Vec<Value> {
    let direct = prepare(doc, |b| {
        b.edit_function_batch(
            ["apply-NarrowEyes", "apply-HappyFace"]
                .map(|id| FunctionEdit::RemoveControl { id: id.into() })
                .to_vec(),
        )
    });
    let mut a = MotionPreview::new(doc);
    let mut b = MotionPreview::new(&direct);
    let eye = parameter(doc, "EyeOpen");
    let joy = parameter(doc, "Joy");
    for (time, input, output) in [(0.5, 1., 0.6), (1., 0., 1.)] {
        a.schedule_parameter_input(joy, time, input).unwrap();
        b.schedule_parameter_input(eye, time, output).unwrap();
    }
    let mut result = Vec::new();
    for frame in (1..=120).chain([37, 92, 60, 120]) {
        let t = frame as f32 / 60.;
        for p in [&mut a, &mut b] {
            p.advance_to_with_progress(t, |_, _| true).unwrap();
        }
        assert_eq!(a.snapshot().parameters[eye], b.snapshot().parameters[eye]);
        assert_eq!(a.snapshot().parameters[Y], b.snapshot().parameters[Y]);
        assert_eq!(a.physics_snapshot(), b.physics_snapshot());
        let row = observation(&a, eye, false);
        assert_eq!(row, observation(&a, eye, false));
        result.push(row);
    }
    for p in [&mut a, &mut b] {
        p.seek(0.75).unwrap();
        p.stabilize_physics();
    }
    assert_eq!(a.snapshot().parameters[eye], 0.6);
    assert_eq!(a.physics_snapshot(), b.physics_snapshot());
    result.push(observation(&a, eye, false));
    result
}

fn slider_frames(doc: &DocumentState) -> Vec<Value> {
    let face = &doc.rig().unwrap().constraints[0];
    [
        (false, 1., 15.),
        (true, 1., 0.),
        (false, 0., 0.),
        (false, 0.5, 6.25),
    ]
    .into_iter()
    .map(|(reverse, mix, x)| {
        let mut constraint = face.clone();
        constraint.setup.insert(ConstraintChannel::Mix, mix);
        let state = prepare(doc, |b| {
            b.replace_skeletal_constraint(constraint)?;
            if reverse {
                b.move_skeletal_constraint(&face.id, 1)?;
            }
            Ok(())
        });
        let mut result = zipzi_core::evaluation::EvaluatedRigPose {
            constraint_trace: Some(vec![]),
            ..Default::default()
        };
        let status = zipzi_core::FrameEvaluator::default().evaluate_rig_with_pose(
            &state,
            &Default::default(),
            Default::default(),
            &mut Default::default(),
            &mut result,
        );
        assert!(status.is_ok(), "{status:?}");
        assert_eq!(result.worlds[2].origin[0], x);
        assert_eq!(result.worlds[3].origin[0], x + 2.);
        let mut replay = MotionPreview::new(&state);
        let bone = &state.rig().unwrap().bones[2].id;
        let trace = replay.seek_with_trace(0., bone, |_, _| true).unwrap();
        let steps = trace.rig.unwrap();
        if !reverse && mix > 0. {
            assert_eq!(steps.sliders.len(), 2);
            assert_eq!(steps.sliders[1].mix, mix);
            assert_eq!(steps.sliders[1].input, f64::from(mix) * 0.5);
            let entry = trace.contributions.last().unwrap();
            assert_eq!(trace.sources[entry.source].target.as_ref(), Some(bone));
            assert_eq!(entry.after, Some(x as f32));
            assert_eq!(trace.sources[entry.source].path[0], "sample");
        }
        assert_eq!(
            steps
                .sliders
                .iter()
                .filter(|s| s.instance == zipzi_core::function::slider_instance(&face.id))
                .count(),
            usize::from(mix != 0.)
        );
        json!([
            reverse,
            mix,
            result.worlds[2].origin,
            result.worlds[3].origin,
            result.constraint_values,
            result.constraint_trace
        ])
    })
    .collect()
}

fn scenarios(name: &str, doc: &DocumentState) -> Vec<(&'static str, Vec<Value>)> {
    match name {
        "hair" => vec![
            ("hair", hair_frames(doc)),
            ("edited", hair_frames(&edit_add(doc))),
        ],
        "joy" => vec![("joy", joy_frames(doc))],
        "slider" => vec![("slider", slider_frames(doc))],
        _ => unreachable!(),
    }
}

fn matches(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| matches(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|e| matches(v, e)))
        }
        (Value::Number(a), Value::Number(b)) if a.is_f64() && b.is_f64() => {
            // The baseline was recorded on Apple Silicon. Compare at the original
            // solver precision, allowing for platform math libraries elsewhere.
            let a = a.as_f64().unwrap() as f32;
            let b = b.as_f64().unwrap() as f32;
            a == b
                || (!cfg!(all(target_os = "macos", target_arch = "aarch64"))
                    && (a - b).abs() < 1e-6)
        }
        _ => actual == expected,
    }
}

#[test]
fn recorded_function_trajectories_and_two_reopens() {
    for name in ["hair", "joy", "slider"] {
        let loaded = load_native_with_resources(&fixture(&format!("{name}-v53.zipzi"))).unwrap();
        assert_eq!(loaded.document_version, 53);
        support::verify_function_archive(&loaded.document, &loaded.resources);
        let bytes = native_bytes_with_resources(&loaded.document, &loaded.resources);
        let saved = load_native_with_resources(&bytes).unwrap();
        assert_eq!(
            saved.document_version,
            zipzi_project::codec::CURRENT_DOCUMENT_VERSION
        );
        assert_eq!(loaded.document.physics(), saved.document.physics());
        assert_eq!(loaded.document.pose(), saved.document.pose());
        let runs = scenarios(name, &loaded.document);
        assert_eq!(runs, scenarios(name, &saved.document));
        for (case, rows) in runs {
            let golden = String::from_utf8(fixture(&format!("{case}.jsonl"))).unwrap();
            assert_eq!(rows.len(), golden.lines().count());
            for (index, (row, line)) in rows.iter().zip(golden.lines()).enumerate() {
                let expected = serde_json::from_str(line).unwrap();
                assert!(
                    matches(row, &expected),
                    "{case} sample {index}: {row} vs {line}"
                );
            }
        }
    }
}

#[test]
fn expression_applications_keep_order_identity_units_and_implicit_add() {
    use zipzi_core::document::ExpressionBlend;
    use zipzi_core::function::{SourceStatus, Stage, Target, Unit};
    let loaded = load_native_with_resources(&fixture("hair-v53.zipzi")).unwrap();
    let base = &loaded.document;
    let binding = base.expression_binding(ADD).unwrap();
    assert_eq!(binding.phase, Stage::Expression);
    let root = &binding.instance_id;
    let mut add = base.expression(ADD).unwrap().clone();
    let old = add.entries[0].id.clone();
    let mut copy = add.entries[0].clone();
    copy.id = "00000000-0000-4000-8000-00000000da22".into();
    copy.blend = None;
    let first = copy.id.clone();
    add.entries.insert(0, copy);
    let both = prepare(base, |b| b.replace_expression(add.clone()));
    let program = both.function_snapshot().unwrap();
    let samples = program.sample_instance(root, &Default::default()).unwrap();
    assert_eq!(samples.len(), 2);
    assert_eq!(samples[0].0.id, first);
    assert!(matches!(
        samples[0].0.target,
        Target::Expression { blend: None, .. }
    ));
    assert_eq!(samples[1].0.id, old);
    assert!(matches!(
        samples[1].0.target,
        Target::Expression {
            blend: Some(ExpressionBlend::Add),
            ..
        }
    ));
    assert_ne!(samples[0].1.definition, samples[1].1.definition);
    assert_eq!(samples[1].1.scalar(), Some(0.2));
    assert_eq!(samples[0].1.scalar(), samples[1].1.scalar());
    assert_eq!(
        both.function_sources(&old).unwrap()[0].status,
        SourceStatus::Shadowed {
            first: first.clone()
        }
    );
    assert_eq!(hair_frames(base), hair_frames(&both));
    add.entries.swap(0, 1);
    add.entries[1].blend = Some(ExpressionBlend::Multiply);
    add.entries[1].value = 0.75;
    let reordered = prepare(&both, |b| b.replace_expression(add.clone()));
    let projected = reordered.function_data().unwrap();
    assert!(!projected.function_graph.instances.contains_key(root));
    assert!(!projected
        .function_graph
        .functions
        .contains_key(&samples[0].1.definition));
    let reopened =
        load_native_with_resources(&native_bytes_with_resources(&reordered, &loaded.resources))
            .unwrap()
            .document;
    assert_eq!(reopened.expression(ADD), Some(&add));
    assert_eq!(reopened.expression_binding(ADD), Some(binding));
    let updated = reopened.function_snapshot().unwrap();
    let results = updated.sample_instance(root, &Default::default()).unwrap();
    assert_eq!(results[0], samples[1]);
    assert_eq!(results[1].1.definition, samples[0].1.definition);
    assert_eq!(results[1].1.scalar(), Some(0.75));
    assert_eq!(
        updated.scalar_outputs(root),
        [(old.as_str(), Unit::Control), (first.as_str(), Unit::Ratio)]
    );
    assert_eq!(hair_frames(base), hair_frames(&reopened));
}

#[test]
fn state_reads_are_scoped_to_the_session_and_do_not_advance_physics() {
    let doc = load_native_with_resources(&fixture("hair-v53.zipzi"))
        .unwrap()
        .document;
    let mut combined = Schedule::reference().preview(&doc);
    let mut input = Schedule::reference().preview(&doc);
    input.set_physics_enabled(false);
    let mut direct = zipzi_animation::PhysicsPreview::new(&doc);
    let mut integrations = 0;
    for (i, dt) in [0., 0.01, 0.2, 0.015, 0.031, 0.2, 0.5, 0.05, 1.1, 0.15]
        .into_iter()
        .enumerate()
    {
        let raw = input.advance(dt).unwrap();
        for (id, value) in &raw.parameters {
            direct.set_parameter(id, *value).unwrap();
        }
        assert_eq!(
            &combined.advance(dt).unwrap().parameters,
            direct.advance(dt).unwrap()
        );
        assert!(input.function_states().is_empty());
        let states = combined.function_states();
        let state = &states[0];
        assert_eq!(state.steps, i as u64 + 1);
        integrations += u64::from(state.last_substeps);
        assert_eq!(state.integrations, integrations);
        let rigs = combined.physics_snapshot();
        if let Some(rig) = rigs.first() {
            assert_eq!(state.slots, rig.node_ids);
            for _ in 0..2 {
                let output = combined.physics_output(&state.address, &rig.output_ids[0]);
                assert_eq!(output, rig.outputs[0].as_ref());
                combined.evaluate_drawables().unwrap();
            }
        }
        assert_eq!(states, combined.function_states());
    }
    assert!(integrations > 30);
    combined.stabilize_physics();
    let stabilized = combined.function_states();
    assert_eq!(stabilized[0].integrations, integrations);
    assert_eq!(stabilized[0].stabilizations, 1);
    let mut cold = Schedule::reference().preview(&doc);
    cold.set_seek_cache_budget(0);
    for t in [3.37, 1., 1.01, 3.37, 0., 1., 3.0, 1.0] {
        assert_eq!(combined.seek(t).unwrap(), cold.seek(t).unwrap());
        let states = combined.function_states();
        let mut reference = cold.function_states();
        assert_ne!(states[0].address.session, reference[0].address.session);
        if let Some(rig) = combined.physics_snapshot().first() {
            assert!(cold
                .physics_output(&states[0].address, &rig.output_ids[0])
                .is_none());
        }
        reference[0]
            .address
            .session
            .clone_from(&states[0].address.session);
        assert_eq!(states, reference);
        assert_eq!(states[0].stabilizations, 0);
        let stats = combined.seek_cache_stats();
        assert!(combined.seek_with_progress(6., |i, _| i < 120).is_err());
        assert_eq!(states, combined.function_states());
        assert_eq!(stats, combined.seek_cache_stats());
    }
    let budget =
        combined.seek_cache_stats().estimated_bytes / combined.seek_cache_stats().checkpoints;
    combined.set_seek_cache_budget(budget * 2);
    combined.seek(11.).unwrap();
    assert!(combined.seek_cache_stats().evictions > 0);
    assert_eq!(combined.snapshot(), cold.seek(11.).unwrap());
}

#[test]
fn physics_calls_consume_the_workspace_at_each_substep_and_require_history() {
    use zipzi_core::function::{Driver, FunctionDef, Stage, Target};
    let loaded = load_native_with_resources(&fixture("hair-v53.zipzi")).unwrap();
    let base = &loaded.document;
    let owner = &base.physics().as_ref().unwrap().id;
    let multi = zipzi_project::import_physics3(
        base,
        owner,
        include_str!("../../../fixtures/animation_cpu/multi.physics3.json"),
    )
    .unwrap()
    .candidate;
    let binding = multi.physics_binding().unwrap();
    assert_eq!(binding.phase, Stage::Physics);
    let root = &binding.instance_id;
    let p = multi.function_snapshot().unwrap();
    let instance = &p.instances()[root];
    let groups = &multi.physics().as_ref().unwrap().data.settings;
    let FunctionDef::Composite(c) = p.definition(root).unwrap() else {
        panic!()
    };
    assert_eq!(c.calls.len(), 2);
    for (i, g) in groups.iter().enumerate() {
        let call = &c.calls[i];
        assert_eq!(call.id, g.id);
        let FunctionDef::PhysicsRig(rig) = p.definition(&call.function_id).unwrap() else {
            panic!()
        };
        assert_eq!(rig.nodes, g.vertices);
        let Driver::PhysicsInput { source, .. } = &instance.drivers[&g.inputs[0].id] else {
            panic!()
        };
        assert_eq!(source, &g.inputs[0].source);
        let Target::Physics { mapping } = &instance.applications[i].target else {
            panic!()
        };
        assert_eq!(mapping, &g.outputs[0]);
        let output = &mapping.id;
        assert!(p.requires_session(root, output));
        let err = p
            .sample_outputs(root, &Default::default(), &[output])
            .unwrap_err();
        assert_eq!(err.code, "FUNCTION_SESSION_REQUIRED");
        assert!(err.message.contains(&call.id));
        assert!(err.message.contains(output));
    }
    let mut differentiated = false;
    for fps in [30., 120.] {
        let mut asset = multi.physics().as_ref().unwrap().as_ref().clone();
        asset.data.meta.fps = Some(fps);
        let doc = prepare(&multi, |b| b.replace_physics(Some(asset)));
        let reopened =
            load_native_with_resources(&native_bytes_with_resources(&doc, &loaded.resources))
                .unwrap()
                .document;
        assert_eq!(reopened.physics(), doc.physics());
        assert_eq!(reopened.physics_binding(), Some(binding));
        assert_eq!(
            reopened.function_snapshot().unwrap().instances()[root],
            *instance
        );
        let mut preview = MotionPreview::new(&reopened);
        preview.schedule_parameter_input(PARAM, 0., 0.75).unwrap();
        let trace = preview.seek_with_trace(1. / 30., Y, |_, _| true).unwrap();
        let steps = trace.states[0].last_substeps;
        assert_eq!(steps, if fps == 30. { 1 } else { 2 });
        assert_eq!(trace.states[1].last_substeps, steps);
        for step in 1..=steps {
            let rows: Vec<_> = trace
                .contributions
                .iter()
                .filter(|r| r.substep == Some(step))
                .collect();
            assert_eq!(rows.len(), 4);
            let order: Vec<_> = rows
                .iter()
                .map(|r| trace.sources[r.source].record.as_str())
                .collect();
            assert_eq!(
                order,
                [
                    &groups[0].inputs[0].id,
                    &groups[0].outputs[0].id,
                    &groups[1].inputs[0].id,
                    &groups[1].outputs[0].id
                ]
            );
            assert_eq!(rows[1].after, rows[2].value);
            assert_eq!(rows[1].after, rows[3].before);
            differentiated |= rows[1].after != rows[1].before;
        }
        let mut isolated = zipzi_animation::PhysicsPreview::new(&reopened);
        isolated.set_parameter(PARAM, 0.75).unwrap();
        preview.reset();
        for dt in [0.18, 0., 0.01, 0.03, 0.23, 5.1] {
            isolated.set_parameter(Y, 0.).unwrap();
            assert_eq!(
                preview.advance(dt).unwrap().parameters[Y],
                isolated.advance(dt).unwrap()[Y]
            );
        }
    }
    assert!(differentiated);
}

#[test]
fn breath_is_a_pure_time_sample_and_an_opt_in_interactive_write() {
    use zipzi_core::function::SourceKind;
    let loaded = load_native_with_resources(&fixture("hair-v53.zipzi")).unwrap();
    let base = &loaded.document;
    assert_eq!(base.breath_binding(), None);
    let mut settings = base.editor_state().clone();
    settings.breath_preview_parameters = Some(vec![PARAM.into()]);
    let configured = prepare(base, |b| b.set_editor_state(settings));
    let doc =
        load_native_with_resources(&native_bytes_with_resources(&configured, &loaded.resources))
            .unwrap()
            .document;
    let binding = doc.breath_binding().unwrap();
    let p = doc.function_snapshot().unwrap();
    let mut normal = MotionPreview::new(&doc);
    let mut interactive = MotionPreview::interactive(&doc, 3);
    for t in [0., 1., 2.5, 0.25, 1.] {
        let value = p
            .sample(&binding.instance_id, &[("time".to_owned(), t)].into())
            .unwrap()["value"]
            .scalar()
            .unwrap();
        assert_eq!(normal.seek(t).unwrap().parameters[PARAM], 0.);
        let trace = interactive.seek_with_trace(t, PARAM, |_, _| true).unwrap();
        let sample = trace
            .contributions
            .iter()
            .find(|e| trace.sources[e.source].kind == SourceKind::Breath)
            .unwrap();
        assert_eq!(sample.before, Some(0.));
        assert_eq!(sample.value, Some(value));
        assert_eq!(sample.after, Some(interactive.snapshot().parameters[PARAM]));
        assert_eq!(sample.after, Some(value));
    }
    let mut settings = doc.editor_state().clone();
    settings.breath_preview_parameters = Some(vec![]);
    let disabled = prepare(&doc, |b| b.set_editor_state(settings));
    assert!(disabled.breath_binding().is_none());
    assert_eq!(
        disabled.editor_state().breath_preview_parameters,
        Some(vec![])
    );
}

#[test]
fn mouse_mapping_preserves_axis_direction_range_and_release_even_after_seek() {
    use zipzi_core::{
        document::{CursorPreviewAxis, CursorPreviewBinding},
        function::SourceKind,
    };
    let loaded = load_native_with_resources(&fixture("hair-v53.zipzi")).unwrap();
    let base = &loaded.document;
    let binding = CursorPreviewBinding {
        axis: CursorPreviewAxis::RightX,
        influence_percent: 50.,
        reversed: true,
    };
    let mut settings = base.editor_state().clone();
    settings.cursor_preview_bindings = Some([(PARAM.into(), binding)].into());
    let configured = prepare(base, |b| b.set_editor_state(settings));
    let doc =
        load_native_with_resources(&native_bytes_with_resources(&configured, &loaded.resources))
            .unwrap()
            .document;
    assert_eq!(doc.cursor_bindings()[PARAM], binding);
    let root = doc.cursor_binding(PARAM).unwrap();
    let p = doc.function_snapshot().unwrap();
    let sample = p
        .sample(&root.instance_id, &[("axis".to_owned(), -0.8)].into())
        .unwrap()["value"]
        .scalar()
        .unwrap();
    assert_eq!(sample, 0.4);
    let mut preview = MotionPreview::interactive(&doc, 11);
    preview
        .schedule_cursor_input(PARAM, 0., Some(sample))
        .unwrap();
    preview.schedule_cursor_input(PARAM, 1., None).unwrap();
    for t in [0., 1., 0., 1.] {
        let trace = preview.seek_with_trace(t, PARAM, |_, _| true).unwrap();
        let row = trace
            .contributions
            .iter()
            .find(|v| trace.sources[v.source].kind == SourceKind::Cursor)
            .unwrap();
        assert_eq!(row.value, (t == 0.).then_some(sample));
        assert_eq!(row.after, Some(if t == 0. { sample } else { 0. }));
    }
}

#[test]
fn automatic_blink_replays_seed_overrides_and_motion_pauses() {
    use zipzi_core::function::SourceKind;
    let base = load_native_with_resources(&fixture("hair-v53.zipzi"))
        .unwrap()
        .document;
    let settings = zipzi_project::model3::import_settings(
        &base,
        &json!({"Groups":[
            {"Target":"Parameter","Name":"EyeBlink","Ids":["ParamX"]}
        ]}),
    )
    .unwrap();
    let doc = prepare(&base, |b| b.set_model3_settings(settings));
    let id = doc.blink_binding().unwrap().instance_id;
    let program = doc.function_snapshot().unwrap();
    assert!(program.requires_session(&id, "value"));
    assert_eq!(
        program.sample(&id, &Default::default()).unwrap_err().code,
        "FUNCTION_SESSION_REQUIRED"
    );
    assert_eq!(
        MotionPreview::new(&doc).seek(0.).unwrap().parameters[PARAM],
        0.
    );
    let make = || {
        let mut p = MotionPreview::interactive(&doc, 7);
        p.schedule_parameter_input(PARAM, 0.25, 0.4).unwrap();
        p.release_parameter_input(PARAM, 0.5).unwrap();
        p.schedule_motion(MOTION, 2.).unwrap();
        p
    };
    let mut warm = make();
    let mut saw_closed = false;
    for t in [0., 0.25, 0.5, 1.8, 2.25, 4., 1.8, 0.25, 0.5, 1.8, 2.25] {
        let trace = warm.seek_with_trace(t, PARAM, |_, _| true).unwrap();
        let v = warm.snapshot().parameters[PARAM];
        let actual = trace
            .contributions
            .iter()
            .find(|r| trace.sources[r.source].kind == SourceKind::AutoEyeBlink);
        assert_eq!(v, make().seek(t).unwrap().parameters[PARAM]);
        if t == 0.25 || t == 2.25 {
            assert!(actual.is_none());
            if t == 0.25 {
                assert_eq!(v, 0.4);
            }
        } else if t < 2. {
            assert_eq!(actual.unwrap().after, Some(v));
            if t == 1.8 {
                saw_closed |= v < 0.1;
            } else {
                assert_eq!(v, 1.);
            }
        }
    }
    assert!(saw_closed);
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 1e-6, "{actual} vs {expected}");
}

#[test]
fn schedule_sensitivity_and_fractional_seek() {
    let base = load_native_with_resources(&fixture("hair-v53.zipzi"))
        .unwrap()
        .document;
    for (doc, x, y, end) in [
        (&base, 0.69166666, -0.0046584588, 0.6849999),
        (&edit_add(&base), 0.89166665, -0.0038300725, 0.8849999),
    ] {
        let mut preview = Schedule::reference().preview(doc);
        let frame = preview.seek(1.).unwrap();
        near(frame.parameters[PARAM], x);
        near(frame.parameters[Y], y);
        let expected = preview.seek(3.37).unwrap().clone();
        near(expected.parameters[PARAM], end);
        near(expected.parameters[Y], -0.0054869647);
        near(expected.motion_positions[0].local_time, 0.97);
        let outputs = observation(&preview, PARAM, true);
        preview.seek(1.01).unwrap();
        assert_eq!(preview.seek(3.37).unwrap(), &expected);
        assert_eq!(observation(&preview, PARAM, true), outputs);
        let mut cold = Schedule::reference().preview(doc);
        cold.set_seek_cache_budget(0);
        assert_eq!(cold.seek(3.37).unwrap(), &expected);
        assert_eq!(observation(&cold, PARAM, true), outputs);
    }
    let mut once = Schedule::reference();
    once.motions.pop();
    let mut preview = once.preview(&base);
    let s = preview.seek(3.37).unwrap();
    near(s.parameters[PARAM], 0.85999995);
    near(s.motion_positions[0].local_time, 1.32);
    near(s.parameters[Y], -0.0054869647);
    for (manual, x, y) in [(true, 1., 0.13501745), (false, 0.2, 0.00001663)] {
        let mut schedule = Schedule::reference();
        schedule.motions.clear();
        if !manual {
            schedule.manual = None;
        }
        let mut preview = schedule.preview(&base);
        let s = preview.seek(1.25).unwrap();
        near(s.parameters[PARAM], x);
        near(s.parameters[Y], y);
    }
    let mut schedule = Schedule::reference();
    assert_eq!(
        schedule
            .preview(&base)
            .seek(1.6)
            .unwrap()
            .active_expressions,
        [ADD, ADD]
    );
    schedule.expressions.pop();
    assert_eq!(
        schedule
            .preview(&base)
            .seek(1.6)
            .unwrap()
            .active_expressions,
        [ADD]
    );
}

#[test]
fn playback_costs() {
    use std::time::Instant;
    let loaded = load_native_with_resources(&fixture("hair-v53.zipzi")).unwrap();
    let doc = &loaded.document;
    let mut samples = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for _ in 0..9 {
        let start = Instant::now();
        let mut preview = Schedule::reference().preview(doc);
        preview
            .advance_to_with_progress(1. / 60., |_, _| true)
            .unwrap();
        preview.evaluate_drawables().unwrap();
        samples[0].push(start.elapsed());
        let start = Instant::now();
        for i in 2..=61 {
            preview
                .advance_to_with_progress(i as f32 / 60., |_, _| true)
                .unwrap();
            preview.evaluate_drawables().unwrap();
        }
        samples[1].push(start.elapsed());
        preview.clear_seek_cache();
        let start = Instant::now();
        preview.seek(3.37).unwrap();
        samples[2].push(start.elapsed());
        preview.seek(1.01).unwrap();
        let start = Instant::now();
        preview.seek(3.37).unwrap();
        samples[3].push(start.elapsed());
        if samples[0].len() == 1 {
            println!("warm replay {:?}", preview.seek_cache_stats());
        }
    }
    for (label, mut values) in ["first", "60 frames", "cold seek", "warm seek"]
        .into_iter()
        .zip(samples)
    {
        values.sort();
        println!("{label} median {:?}", values[4]);
    }
}

#[test]
fn upstream_writers_are_separate_from_replayed_contributions() {
    use zipzi_core::function::{SourceKind as K, SourceStatus};
    let doc = load_native_with_resources(&fixture("hair-v53.zipzi"))
        .unwrap()
        .document;
    let mesh = &doc.mesh_order()[0];
    let sources = doc.function_sources(mesh).unwrap();
    let kinds: Vec<_> = sources.iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds[9..],
        [
            K::Shape,
            K::PhysicsOutput,
            K::PhysicsInput,
            K::Motion,
            K::Expression
        ]
    );
    assert_eq!(kinds[..10], [K::Shape; 10]);
    assert!(sources[..10].iter().all(|s| s.inputs == [Y]));
    assert_eq!(
        sources[1..10]
            .iter()
            .filter_map(|s| s.property.as_ref())
            .collect::<std::collections::HashSet<_>>()
            .len(),
        9
    );
    let physics = 10;
    let expression_source = 13;
    assert_eq!(sources[physics].target.as_deref(), Some(Y));
    assert_eq!(sources[11].inputs, [PARAM]);
    assert_eq!(
        sources[12].path,
        [doc.motion(MOTION).unwrap().tracks[0].id.clone()]
    );
    assert_eq!(
        sources[expression_source].record,
        doc.expression(ADD).unwrap().entries[0].id
    );
    let mut preview = Schedule::reference().preview(&doc);
    let cold = preview.seek(1.).unwrap().clone();
    let trace = preview.seek_with_trace(1., mesh, |_, _| true).unwrap();
    assert_eq!(trace.step, 60);
    assert_eq!(trace.states, preview.function_states());
    assert_eq!(trace.states[0].steps, 60);
    assert_eq!(trace.sources, sources);
    assert_eq!(preview.snapshot(), &cold);
    let expression = trace
        .contributions
        .iter()
        .find(|v| v.source == expression_source)
        .unwrap();
    near(expression.before.unwrap(), 0.49166666);
    near(expression.after.unwrap(), 0.69166666);
    assert_eq!(expression.value, Some(0.2));
    let output = trace
        .contributions
        .iter()
        .find(|v| v.source == physics && v.substep.is_none())
        .unwrap();
    assert_eq!(output.after, Some(cold.parameters[Y]));
    let trace = preview.seek_with_trace(1.6, mesh, |_, _| true).unwrap();
    let activations: Vec<_> = trace
        .contributions
        .iter()
        .filter(|v| v.source == expression_source)
        .map(|v| v.activation)
        .collect();
    assert_eq!(activations, [Some(0), Some(1)]);
    preview.set_physics_enabled(false);
    let trace = preview.seek_with_trace(0.1, mesh, |_, _| true).unwrap();
    assert_eq!(
        trace.participation[physics],
        zipzi_animation::Participation::Bypassed
    );
    assert_eq!(
        trace.participation[expression_source],
        zipzi_animation::Participation::Inactive
    );
    let mut physics = doc.physics().clone().unwrap();
    std::sync::Arc::make_mut(&mut std::sync::Arc::make_mut(&mut physics).data.settings[0])
        .enabled = false;
    let disabled = prepare(&doc, |b| b.set_physics(Some(physics)));
    assert_eq!(
        disabled.function_sources(Y).unwrap()[0].status,
        SourceStatus::Disabled
    );
}

#[test]
fn ordinary_motion_and_control_paths_resolve_without_a_permanent_program() {
    use zipzi_core::function::SourceKind as K;
    let base = cache::combined_cache_document();
    assert!(base.function_program().is_none());
    let sources = base.function_sources(PARAM).unwrap();
    assert_eq!(
        sources.iter().map(|s| s.kind).collect::<Vec<_>>(),
        [K::Motion, K::Expression]
    );
    let doc = load_native_with_resources(&fixture("joy-v53.zipzi"))
        .unwrap()
        .document;
    let mut preview = MotionPreview::new(&doc);
    preview
        .schedule_parameter_input(parameter(&doc, "Joy"), 0.5, 1.)
        .unwrap();
    let trace = preview.seek_with_trace(0.75, Y, |_, _| true).unwrap();
    let rows: Vec<_> = trace
        .contributions
        .iter()
        .filter_map(|c| {
            let s = &trace.sources[c.source];
            (s.kind == K::Control).then_some((s.path.as_slice(), c.after))
        })
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, ["use-HappyFace", "delta"]);
    assert_eq!(rows[0].1, Some(0.8));
    assert_eq!(rows[1].0, ["use-NarrowEyes", "gain"]);
    assert_eq!(rows[1].1, Some(0.6));
}

#[test]
fn expression_clocks_are_per_activation_and_sampling_does_not_queue_or_fade() {
    use zipzi_core::document::{MotionCurve, MotionKey, MotionSegment};
    use zipzi_core::function::{
        Curve, CurveSignature, Domain, Driver, FunctionDef, Input, SourceKind, Unit,
    };
    let loaded = load_native_with_resources(&fixture("hair-v53.zipzi")).unwrap();
    let base = loaded.document.clone();
    let mut graph = base.native_stage_graph().unwrap();
    let root = &base.expression_binding(ADD).unwrap().instance_id;
    let domain = Domain::Seconds {
        duration: 2.,
        fps: 30.,
        restricted_beziers: false,
    };
    let FunctionDef::Composite(body) = graph.functions.get_mut(root).unwrap() else {
        panic!()
    };
    let entry = body.calls[0].id.clone();
    let key = body.calls[0].function_id.clone();
    body.inputs.push(Input {
        id: "time".into(),
        name: "time".into(),
        domain,
    });
    body.calls[0].arguments.insert("time".into(), "time".into());
    graph
        .instances
        .get_mut(root)
        .unwrap()
        .drivers
        .insert("time".into(), Driver::Clock { looping: false });
    let curve = Curve {
        before_first: zipzi_contract::function::BeforeFirst::Evaluate,
        signature: Some(CurveSignature {
            domain,
            output: Unit::Control,
        }),
        input_id: "time".into(),
        output_id: "value".into(),
        initial: MotionKey {
            id: "first".into(),
            time: 0.,
            value: 0.2,
        },
        segments: std::sync::Arc::new(vec![MotionSegment::new(
            MotionKey {
                id: "last".into(),
                time: 2.,
                value: 0.6,
            },
            MotionCurve::Linear {},
        )]),
    };
    graph
        .functions
        .insert(key.clone(), FunctionDef::Curve(curve.clone()));
    let doc = base.clone().restore_native_stages(&graph).unwrap();
    let edited = edit_add(&doc);
    let changed = edited.expression_curve(ADD, &entry).unwrap();
    assert_eq!(changed.initial.value, 0.4);
    assert_eq!(changed.segments, curve.segments);
    let mut bad = graph.clone();
    let FunctionDef::Curve(c) = bad.functions.get_mut(&key).unwrap() else {
        panic!()
    };
    c.signature.as_mut().unwrap().output = Unit::Ratio;
    assert!(base.clone().restore_native_stages(&bad).is_err());
    let copy =
        load_native_with_resources(&native_bytes_with_resources(&doc, &loaded.resources)).unwrap();
    let doc = &copy.document;
    assert_eq!(doc.native_stage_graph().unwrap(), graph);
    for err in [
        zipzi_project::export_expression3(doc, ADD).unwrap_err(),
        zipzi_project::export_available_expression3(doc, ADD).unwrap_err(),
    ] {
        assert_eq!(err.code, "FUNCTION_EXPORT_UNSUPPORTED");
        assert!(err.message.contains(&key));
    }
    assert_eq!(
        doc.check_flat_export(None).unwrap_err().code,
        "FUNCTION_EXPORT_UNSUPPORTED"
    );
    let mut schedule = Schedule::reference();
    schedule.motions.clear();
    schedule.manual = None;
    let mut p = schedule.preview(doc);
    let mut cold = schedule.preview(doc);
    cold.set_seek_cache_budget(0);
    let program = doc.function_snapshot().unwrap();
    for t in [1.6, 2.9, 0.5, 1.6, 1.6] {
        let tr = p.seek_with_trace(t, PARAM, |_, _| true).unwrap();
        let before = p.snapshot().clone();
        let rows = tr
            .contributions
            .iter()
            .filter(|v| tr.sources[v.source].kind == SourceKind::Expression)
            .collect::<Vec<_>>();
        if t == 1.6 {
            assert_eq!(rows.len(), 2);
        }
        for v in rows {
            let elapsed = t - schedule.expressions[v.activation.unwrap()];
            let sample = program
                .sample_instance(root, &[("time".to_string(), elapsed)].into())
                .unwrap();
            near(sample[0].1.scalar().unwrap(), 0.2 + 0.2 * elapsed.min(2.));
            near(v.value.unwrap(), sample[0].1.scalar().unwrap());
            if t == 0.5 {
                near(
                    before.parameters[PARAM],
                    v.value.unwrap() * v.manager_weight.unwrap(),
                );
            }
        }
        assert_eq!(p.snapshot(), &before);
        assert_eq!(cold.seek(t).unwrap(), &before);
    }
}

#[test]
fn stage_edits_preserve_clipboard_links_locks_and_preview_clocks() {
    use zipzi_core::document::{PhysicsPatch, PhysicsProperty, PhysicsRigPatch};
    use zipzi_core::state::PasteDestination;
    let loaded = load_native_with_resources(&fixture("strands-v53.zipzi")).unwrap();
    let doc = &loaded.document;
    let mut preview = zipzi_animation::MotionEditingPreview::new(doc);
    let frame = preview
        .sample_with_expression(doc.motion(MOTION), 1., ADD)
        .unwrap();
    near(frame.parameters[PARAM], 0.9);
    let asset = doc.physics().as_ref().unwrap();
    let (left, right) = (&asset.data.settings[0], &asset.data.settings[1]);
    let mut locked = doc.editor_state().clone();
    locked
        .objects
        .entry(left.vertices[1].id.clone())
        .or_default()
        .locked = true;
    let locked = prepare(doc, |b| b.set_editor_state(locked));
    let patch = PhysicsPatch {
        asset_id: asset.id.clone(),
        asset_changes: vec![],
        rig: Some(PhysicsRigPatch {
            group_id: right.id.clone(),
            changes: vec![PhysicsProperty::VertexMobility {
                id: right.vertices[1].id.clone(),
                value: 0.18,
            }],
        }),
    };
    let mut draft = locked.builder();
    assert_eq!(
        draft.patch_physics(&patch).unwrap_err().code,
        "OBJECT_LOCKED"
    );
    assert!(draft.freeze().is_err());
    let mut draft = doc.builder();
    let copy = doc
        .capture_objects(&[left.id.clone(), right.id.clone()])
        .unwrap();
    let map = draft
        .paste_objects(
            &copy,
            &PasteDestination::Original,
            &Default::default(),
            " copy",
        )
        .unwrap()
        .copied_ids;
    let copy = doc.capture_objects(&[ADD.to_owned()]).unwrap();
    let expr = draft
        .paste_objects(
            &copy,
            &PasteDestination::Original,
            &Default::default(),
            " copy",
        )
        .unwrap()
        .copied_ids;
    let copy = draft.freeze().unwrap().state;
    let links = copy.physics_links();
    assert_eq!(links.len(), 2);
    assert_eq!(links[&map[&right.id]], map[&left.id]);
    let entry = &doc.expression(ADD).unwrap().entries[0].id;
    let curve = copy.expression_curve(&expr[ADD], &expr[entry]).unwrap();
    assert_eq!(curve.initial.id, expr[entry]);
    assert_eq!(
        curve.segments,
        doc.expression_curve(ADD, entry).unwrap().segments
    );
    let patched = prepare(&copy, |b| b.patch_physics(&patch));
    for g in &patched.physics().as_ref().unwrap().data.settings {
        if g.id == left.id || g.id == right.id {
            assert_eq!(g.vertices[1].mobility, 0.18);
        } else {
            assert_ne!(g.vertices[1].mobility, 0.18);
        }
    }
    let reopened =
        load_native_with_resources(&native_bytes_with_resources(&patched, &loaded.resources))
            .unwrap();
    assert_eq!(
        reopened.document.native_stage_graph().unwrap(),
        patched.native_stage_graph().unwrap()
    );
}

#[test]
fn expression_commands_copy_the_draft_curve_and_use_document_order() {
    use zipzi_core::document::ExpressionEdit;
    let loaded = load_native_with_resources(&fixture("strands-v53.zipzi")).unwrap();
    let doc = &loaded.document;
    let entry = &doc.expression(ADD).unwrap().entries[0].id;
    let duplicate = "00000000-0000-4000-8000-000000000e90";
    let copied = "00000000-0000-4000-8000-000000000e91";
    let first = "00000000-0000-4000-8000-000000000e92";
    let second = "00000000-0000-4000-8000-000000000e93";
    let mut b = doc.builder();
    b.edit_expression(ExpressionEdit::Duplicate {
        source: ADD.into(),
        id: duplicate.into(),
        name: "Duplicate".into(),
        entry_ids: vec![copied.into()],
    })
    .unwrap();
    let snapshot = b.preview().unwrap();
    assert_eq!(
        snapshot
            .expression_curve(duplicate, copied)
            .unwrap()
            .segments,
        doc.expression_curve(ADD, entry).unwrap().segments
    );
    let mut segments = doc
        .expression_curve(ADD, entry)
        .unwrap()
        .segments
        .as_ref()
        .clone();
    segments.last_mut().unwrap().end.value = 0.75;
    b.edit_function(FunctionEdit::ExpressionCurve {
        entry: entry.clone(),
        fps: 30.,
        segments: segments.clone(),
    })
    .unwrap();
    b.edit_expression(ExpressionEdit::DuplicateEntries {
        ids: vec![copied.into(), entry.clone()],
        new_ids: vec![first.into(), second.into()],
        destination: duplicate.into(),
        before: None,
    })
    .unwrap();
    let projection = b.expression_projection(duplicate).unwrap();
    assert_eq!(projection.contribution(&projection.entries[1], 2.), 0.75);
    let mut state = b.freeze().unwrap().state;
    let mut resources = loaded.resources;
    for _ in 0..2 {
        let reopened =
            load_native_with_resources(&native_bytes_with_resources(&state, &resources)).unwrap();
        state = reopened.document;
        resources = reopened.resources;
        let cloned = state.expression_curve(duplicate, first).unwrap();
        assert_eq!(cloned.initial.id, first);
        assert_eq!(cloned.segments.as_ref(), &segments);
        assert_eq!(
            state.expression_curve(duplicate, second).unwrap().segments,
            doc.expression_curve(ADD, entry).unwrap().segments
        );
        assert_eq!(
            state.check_expression_export(duplicate).unwrap_err().code,
            "FUNCTION_EXPORT_UNSUPPORTED"
        );
    }
}

#[test]
fn opacity_sources_follow_the_real_parameter_used_by_playback() {
    use zipzi_core::function::SourceKind;
    const PART: &str = "00000000-0000-4000-8000-000000000e03";
    const REAL: &str = "00000000-0000-4000-8000-000000000e88";
    let doc = cache::combined_cache_document();
    let with_control = prepare(&doc, |builder| {
        builder.create_parameter(zipzi_core::Parameter {
            id: REAL.into(),
            runtime_id: "Part1".into(),
            name: "Opacity".into(),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })
    });
    for (scene, id) in [(&doc, PART), (&with_control, REAL)] {
        let mut preview = MotionPreview::new(scene);
        preview.schedule_motion(MOTION, 0.).unwrap();
        let trace = preview.seek_with_trace(1., id, |_, _| true).unwrap();
        let writer = trace
            .sources
            .iter()
            .position(|row| row.kind == SourceKind::Motion && row.target.as_deref() == Some(id))
            .unwrap();
        let contribution = trace
            .contributions
            .iter()
            .find(|entry| entry.source == writer)
            .unwrap();
        let parameters = if id == REAL {
            &preview.snapshot().parameters
        } else {
            &preview.snapshot().part_opacity_channels
        };
        assert_eq!(contribution.after, Some(parameters[id]));
        assert!(scene
            .function_sources(PART)
            .unwrap()
            .contains(&trace.sources[writer]));
    }
}

#[test]
fn configured_breath_uses_one_explicit_clock_and_stays_opt_in_after_reopen() {
    use zipzi_core::function::{BreathDef, ScalarMapping};
    let base = cache::document();
    let configured = prepare(&base, |b| {
        b.create_parameter(zipzi_core::Parameter {
            id: Y.into(),
            name: "Default breath".into(),
            runtime_id: "ParamBreath".into(),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })?;
        let mut editor = base.editor_state().clone();
        editor.breath_preview_parameters = Some(vec![PARAM.into(), Y.into()]);
        editor.breath_preset = Some(BreathDef {
            period: 2.,
            center: 0.4,
            amplitude: 0.2,
            phase: std::f32::consts::FRAC_PI_2,
        });
        b.set_editor_state(editor)
    });
    let bytes = native_bytes_with_resources(&configured, &Default::default());
    let copy = load_native_with_resources(&bytes).unwrap();
    let doc = &copy.document;
    assert_eq!(doc.editor_state(), configured.editor_state());
    let p = doc.function_snapshot().unwrap();
    let binding = doc.breath_binding().unwrap();
    let mut playback = MotionPreview::interactive(doc, 77);
    for (t, expected) in [(0., 0.6), (0.5, 0.4), (1., 0.2), (2., 0.6), (0.5, 0.4)] {
        let result = p
            .sample(&binding.instance_id, &[("time".into(), t)].into())
            .unwrap()["value"]
            .scalar()
            .unwrap();
        near(result, expected);
        let frame = playback.seek(t).unwrap();
        for target in [PARAM, Y] {
            near(frame.parameters[target], expected);
        }
        assert_eq!(
            BreathDef::STANDARD.sample(t).to_bits(),
            ScalarMapping::Breath.sample(|_| t).to_bits()
        );
    }
    assert_eq!(MotionPreview::new(doc).seek(0.).unwrap().parameters[Y], 0.);
    let mut damaged = support::project_json(&bytes);
    damaged["document"]["editor_state"]["preferences"]["breath_preset"] =
        json!(configured.editor_state().breath_preset);
    assert!(load_native_with_resources(&support::replace_project_json(&bytes, &damaged)).is_err());
    let mut editor = doc.editor_state().clone();
    editor.breath_preset.as_mut().unwrap().period = 0.;
    assert!(doc.builder().replace_editor_state(editor).is_err());
    let mut editor = doc.editor_state().clone();
    editor.breath_preview_parameters = Some(vec![]);
    let dormant = prepare(doc, |b| b.set_editor_state(editor));
    support::verify_function_archive(&dormant, &Default::default());
}

#[test]
fn configured_automatic_blink_preserves_seed_manual_release_and_pause_on_seek() {
    use zipzi_core::function::AutoEyeBlinkDef;
    let base = load_native_with_resources(&fixture("hair-v53.zipzi")).unwrap();
    let model = zipzi_project::model3::import_settings(
        &base.document,
        &json!({"Groups":[{"Target":"Parameter","Name":"EyeBlink","Ids":["ParamX"]}]}),
    )
    .unwrap();
    let timing = AutoEyeBlinkDef {
        max_wait: 0.,
        closing: 0.1,
        closed: 0.3,
        opening: 0.15,
    };
    let doc = prepare(&base.document, |b| {
        b.set_model3_settings(model)?;
        let mut editor = base.document.editor_state().clone();
        editor.blink_timing = Some(timing);
        b.set_editor_state(editor)
    });
    let bytes = native_bytes_with_resources(&doc, &base.resources);
    let reopened = load_native_with_resources(&bytes).unwrap();
    assert_eq!(reopened.document.editor_state().blink_timing, Some(timing));
    let make = || {
        let mut p = MotionPreview::interactive(&reopened.document, 7);
        p.schedule_parameter_input(PARAM, 0.25, 0.4).unwrap();
        p.release_parameter_input(PARAM, 0.3).unwrap();
        p.schedule_motion(MOTION, 2.).unwrap();
        p
    };
    let mut warm = make();
    for t in [0., 0.2, 0.25, 0.35, 2.25, 3., 0.25, 0.2, 0.35, 2.25] {
        let v = warm.seek(t).unwrap().parameters[PARAM];
        assert_eq!(v, make().seek(t).unwrap().parameters[PARAM]);
        if t == 0.2 || t == 0.35 {
            assert_eq!(v, 0.);
        }
        if t == 0.25 {
            assert_eq!(v, 0.4);
        }
    }
    let mut editor = doc.editor_state().clone();
    editor.blink_timing.as_mut().unwrap().opening = 0.;
    assert!(doc.builder().replace_editor_state(editor).is_err());
    let mut damaged = support::project_json(&bytes);
    damaged["document"]["editor_state"]["preferences"]["blink_timing"]["opening"] = json!(0.);
    assert!(load_native_with_resources(&support::replace_project_json(&bytes, &damaged)).is_err());
}
