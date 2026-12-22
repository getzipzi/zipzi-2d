use super::common::*;
use zipzi_project::import_expression3;

#[test]
fn expression_schedule_edits_reuse_only_unchanged_canonical_history() {
    let expression = "00000000-0000-4000-8000-000000000e06";
    let mut preview = combined_cache_preview();
    preview.advance_to_with_progress(1., |_, _| true).unwrap();
    preview.advance_to_with_progress(60.5, |_, _| true).unwrap();
    let schedules = [
        vec![(expression, 0.2), (expression, 1.5), (expression, 60.5)],
        // Replace a future branch and preserve equal-time activation order.
        vec![
            (expression, 0.2),
            (expression, 1.5),
            (expression, 30.),
            (expression, 30.),
        ],
        vec![(expression, 0.2), (expression, 1.5)],
        vec![],
        vec![(expression, 0.)],
    ];
    for schedule in schedules {
        preview
            .replace_expression_schedule(schedule.iter().copied())
            .unwrap();
        let mut cold = combined_cache_preview();
        cold.set_seek_cache_budget(0);
        cold.replace_expression_schedule(schedule.iter().copied())
            .unwrap();
        let expected = cold.seek(60.5).unwrap().clone();
        let mut steps = 0;
        assert_eq!(
            preview
                .advance_to_with_progress(60.5, |_, total| {
                    steps = total;
                    true
                })
                .unwrap(),
            &expected
        );
        if schedule.last().is_some_and(|(_, time)| *time == 60.5) {
            assert_eq!(steps, 30, "a live switch must not replay 60 seconds");
        }
        // Restoring old checkpoints must load the new schedule, never resurrect
        // a removed future activation or lose an appended one.
        for time in [1., 30., 30.01, 60., 60.5, 61.] {
            assert_eq!(
                preview.seek(time).unwrap(),
                cold.seek(time).unwrap(),
                "time={time}"
            );
        }
    }
}

#[test]
fn future_expression_schedule_edits_preserve_playback_and_invalid_edits_are_atomic() {
    let expression = "00000000-0000-4000-8000-000000000e06";
    let mut preview = combined_cache_preview();
    preview.seek(4.).unwrap();
    let schedule = [(expression, 0.2), (expression, 1.5), (expression, 5.)];
    let snapshot = preview.snapshot().clone();
    preview.replace_expression_schedule(schedule).unwrap();
    assert_eq!(preview.snapshot(), &snapshot);
    let operation = preview.operation().clone();
    let stats = preview.seek_cache_stats();
    preview.replace_expression_schedule(schedule).unwrap();
    assert_eq!(preview.operation(), &operation);
    assert_eq!(preview.seek_cache_stats(), stats);
    for invalid in [
        vec![("missing", 0.)],
        vec![(expression, -1.)],
        vec![(expression, f32::NAN)],
        vec![(expression, 6.), ("missing", 7.)],
    ] {
        assert!(preview.replace_expression_schedule(invalid).is_err());
        assert_eq!(preview.snapshot(), &snapshot);
        assert_eq!(preview.operation(), &operation);
        assert_eq!(preview.seek_cache_stats(), stats);
    }
    let mut cold = combined_cache_preview();
    cold.replace_expression_schedule(schedule).unwrap();
    assert_eq!(
        preview.advance_to_with_progress(6., |_, _| true).unwrap(),
        cold.seek(6.).unwrap()
    );
}

#[test]
fn expression_schedule_edits_respect_cache_budget_and_resume_after_cancellation() {
    let expression = "00000000-0000-4000-8000-000000000e06";
    for budget in [0, 1, 128 * 1024, 16 * 1024 * 1024] {
        let mut preview = combined_cache_preview();
        preview.set_seek_cache_budget(budget);
        preview.advance_to_with_progress(1., |_, _| true).unwrap();
        preview.advance_to_with_progress(10., |_, _| true).unwrap();
        let schedule = [(expression, 0.2), (expression, 1.5), (expression, 10.)];
        preview.replace_expression_schedule(schedule).unwrap();
        assert!(
            preview.snapshot().time < 10.,
            "checkpoint at activation time is already affected"
        );
        assert!(preview
            .advance_to_with_progress(10., |done, _| done < 10)
            .is_err());
        let mut cold = combined_cache_preview();
        cold.replace_expression_schedule(schedule).unwrap();
        assert_eq!(
            preview.advance_to_with_progress(10., |_, _| true).unwrap(),
            cold.seek(10.).unwrap()
        );
        assert!(preview.seek_cache_stats().estimated_bytes <= budget);
        // Cancelled work from one recipe must not leak into its replacement.
        preview
            .replace_expression_schedule([(expression, 0.2)])
            .unwrap();
        cold.replace_expression_schedule([(expression, 0.2)])
            .unwrap();
        assert_eq!(
            preview.advance_to_with_progress(10., |_, _| true).unwrap(),
            cold.seek(10.).unwrap()
        );
    }
}

#[test]
fn immediate_expression_transitions_replace_the_queue_and_invalidate_cached_fades() {
    use zipzi_animation::ExpressionTransition::{Fade, Immediate};
    let expression = "00000000-0000-4000-8000-000000000e06";
    let mut preview = combined_cache_preview();
    preview.seek(8.).unwrap();
    for transition in [Immediate, Fade, Immediate] {
        let schedule = [(expression, 0.2, Fade), (expression, 1.033, transition)];
        preview
            .replace_expression_schedule_with_transitions(schedule)
            .unwrap();
        let mut cold = combined_cache_preview();
        cold.set_seek_cache_budget(0);
        cold.replace_expression_schedule_with_transitions(schedule)
            .unwrap();
        for time in [1.033, 8., 0., 1., 1.033, 1.05, 4.] {
            let snapshot = preview.advance_to_with_progress(time, |_, _| true).unwrap();
            assert_eq!(
                snapshot,
                cold.seek(time).unwrap(),
                "time={time}, transition={transition:?}"
            );
            if time == 1.033 {
                assert_eq!(
                    snapshot.active_expressions.len(),
                    if transition == Immediate { 1 } else { 2 }
                );
            }
        }
    }
    // Immediate applies even at time zero, where a positive authored fade has zero weight.
    let doc = import_expression3(&document(), expression, "Overwrite",
        r#"{"Type":"Live2D Expression","FadeInTime":1,"Parameters":[{"Id":"ParamX","Value":0.75,"Blend":"Overwrite"}]}"#).unwrap().candidate;
    let mut preview = MotionPreview::new(&doc);
    preview
        .replace_expression_schedule_with_transitions([(expression, 0., Immediate)])
        .unwrap();
    assert_eq!(preview.advance(0.).unwrap().parameters[PARAM], 0.75);
    preview
        .replace_expression_schedule([(expression, 0.)])
        .unwrap();
    assert_eq!(preview.advance(0.).unwrap().parameters[PARAM], 0.);
}

#[test]
fn shared_expression_call_samples_pre_queue_inputs_and_each_activation_clock() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/properties/happy-v53.zipzi");
    let loaded = zipzi_project::ProjectIo::new(std::env::temp_dir(), Default::default())
        .load(&path, || true)
        .unwrap();
    let doc = &loaded.document;
    let expression = "60000000-0000-4000-8000-000000000010";
    let id = |name| doc.parameter_by_runtime_id(name).unwrap().id.clone();
    let (smile, eye, cheek) = (id("Smile"), id("EyeOpen"), id("Cheek"));
    let mut runtime = MotionPreview::new(doc);
    let mut solo = zipzi_animation::ExpressionPreview::new(doc);
    for (id, v) in [(&smile, 0.8), (&eye, 1.), (&cheek, 0.)] {
        runtime.set_base_parameter(id, v).unwrap();
        solo.set_base_parameter(id, v).unwrap();
    }
    runtime.schedule_expression(expression, 0.).unwrap();
    solo.schedule_expression(expression, 0.).unwrap();
    for (t, x, y) in [
        (0., 1., 0.),
        (0.5, 0.8, 0.4),
        (1., 0.6, 0.8),
        (2., 0.6, 0.8),
        (0.5, 0.8, 0.4),
    ] {
        let s = runtime.seek(t).unwrap().clone();
        let z = solo.seek(t).unwrap();
        for (id, v) in [(&eye, x), (&cheek, y)] {
            assert!(
                (s.parameters[id] - v).abs() < 1e-6,
                "{t} {id} {}",
                s.parameters[id]
            );
            assert!((z.parameters[id] - v).abs() < 1e-6);
        }
        let trace = runtime.seek_with_trace(t, &eye, |_, _| true).unwrap();
        assert_eq!(runtime.snapshot(), &s);
        assert!(trace.sources.iter().any(|row| row.owner == expression
            && row.path.first().is_some_and(|v| v == "face")
            && row.inputs.contains(&smile)));
    }
    runtime.set_seek_cache_budget(0);
    runtime
        .replace_expression_schedule([(expression, 0.25), (expression, 0.5), (expression, 0.5)])
        .unwrap();
    assert_eq!(runtime.seek(0.).unwrap().parameters[&eye], 1.);
    assert!(runtime.seek_with_progress(3., |_, _| false).is_err());
    for t in [0.5, 0.75, 0.5] {
        let before = runtime.seek(t).unwrap().clone();
        let trace = runtime.seek_with_trace(t, &cheek, |_, _| true).unwrap();
        assert_eq!(runtime.snapshot(), &before);
        let rows = trace
            .contributions
            .iter()
            .filter(|c| trace.sources[c.source].owner == expression)
            .collect::<Vec<_>>();
        if t == 0.5 {
            assert_eq!(rows.len(), 3);
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(row.activation, Some(i));
                let elapsed = if i == 0 { 0.25 } else { 0. };
                assert_eq!(row.elapsed, Some(elapsed));
                assert!((row.value.unwrap() - 0.8 * elapsed).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn linked_expression_failure_preserves_frame_queue_and_motion_history() {
    use zipzi_core::function::{FunctionEdit::*, *};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/properties/happy-v53.zipzi");
    let loaded = zipzi_project::ProjectIo::new(std::env::temp_dir(), Default::default())
        .load(&path, || true)
        .unwrap();
    let id = |i| format!("60000000-0000-4000-8000-{i:012}");
    let mut b = loaded.document.builder();
    let arg = |port: &str, value| FunctionArgument {
        port: port.into(),
        value,
    };
    let val = |unit, value| FunctionValue::Constant { unit, value };
    // A valid graph whose range collapses when the second activation starts.
    // The expression and its new definition belong to one authoring batch.
    b.edit_function_batch(vec![
        CreateComposite {
            id: "dynamic".into(),
            name: "Dynamic".into(),
            inputs: vec![Input {
                id: "t".into(),
                name: "Time".into(),
                domain: Domain::Value {
                    unit: Unit::Seconds,
                },
            }],
        },
        AddScalarOp {
            owner: "dynamic".into(),
            id: "map".into(),
            function: "dynamic-map".into(),
            operation: ScalarOp::Remap {
                input: Unit::Seconds,
                unit: Unit::Control,
            },
            arguments: vec![
                arg("x", val(Unit::Seconds, 0.1)),
                arg("from", val(Unit::Seconds, 0.)),
                arg("to", FunctionValue::Input { input: "t".into() }),
                arg("start", val(Unit::Control, 0.)),
                arg("end", val(Unit::Control, 1.)),
            ],
        },
        ExportOutput {
            owner: "dynamic".into(),
            id: "mapped".into(),
            call: "map".into(),
            output: "value".into(),
        },
        BindExpression {
            expression: id(20),
            call: ExpressionCall {
                id: "face".into(),
                function: "dynamic".into(),
                arguments: [("t".into(), ExpressionInput::Elapsed)].into(),
                outputs: [(id(22), "mapped".into())].into(),
            },
        },
    ])
    .unwrap();
    let doc = b.freeze().unwrap().state;
    let key = |name| doc.parameter_by_runtime_id(name).unwrap().id.clone();
    let eye = key("EyeOpen");
    let mut motion = MotionPreview::new(&doc);
    let mut solo = zipzi_animation::ExpressionPreview::new(&doc);
    macro_rules! check {
        ($preview:ident) => {{
            $preview.set_base_parameter(&key("Smile"), 0.8).unwrap();
            $preview.set_base_parameter(&eye, 1.).unwrap();
            $preview.schedule_expression(&id(10), 0.).unwrap();
            $preview.schedule_expression(&id(20), 1.).unwrap();
            let before = $preview.advance(0.5).unwrap().clone();
            assert_eq!(before.parameters[&eye], 0.8);
            assert!(matches!(
                $preview.advance(0.5),
                Err(zipzi_animation::AnimationError::Evaluation(_))
            ));
            assert_eq!($preview.snapshot(), &before);
            assert!($preview.seek(1.).is_err());
            assert_eq!($preview.snapshot(), &before);
            let retry = $preview.advance(0.25).unwrap().clone();
            assert!((retry.parameters[&eye] - 0.7).abs() < 1e-6);
        }};
    }
    let mut appended = MotionPreview::new(&doc);
    appended.schedule_expression(&id(10), 0.).unwrap();
    appended.seek(0.501).unwrap();
    assert!(appended.schedule_expression("unknown", 1.).is_err());
    appended.schedule_expression(&id(20), 1.).unwrap();
    assert!(appended.advance_to_with_progress(1., |_, _| true).is_err());
    assert_eq!(appended.snapshot().time, 0.501);
    let continued = appended
        .advance_to_with_progress(0.75, |_, _| true)
        .unwrap()
        .clone();
    assert_eq!(appended.seek(0.75).unwrap(), &continued);
    check!(solo);
    check!(motion);
    for time in [0.5, 0.501] {
        let before = motion.seek(time).unwrap().clone();
        let operation = motion.operation().clone();
        let cache = motion.seek_cache_stats();
        assert!(motion.advance_to_with_progress(1., |_, _| true).is_err());
        assert_eq!(motion.snapshot(), &before);
        assert_eq!(motion.operation(), &operation);
        assert_eq!(motion.seek_cache_stats(), cache);
        let retry = motion
            .advance_to_with_progress(0.75, |_, _| true)
            .unwrap()
            .clone();
        assert_eq!(motion.seek(0.75).unwrap(), &retry);
    }
}
