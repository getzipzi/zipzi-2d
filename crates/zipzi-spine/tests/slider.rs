use serde_json::{json, Value};
use zipzi_core::{
    skeleton::RigPoseInput,
    state::{DocumentState, OwnedDocument},
    Part,
};
const PART: &str = "00000000-0000-4000-8000-000000000002";
fn document() -> DocumentState {
    DocumentState::from_owned(OwnedDocument {
        id: "00000000-0000-4000-8000-000000000001".into(),
        parts: vec![Part {
            id: PART.into(),
            runtime_id: "Actor".into(),
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap()
}
fn load(source: &Value) -> DocumentState {
    let mut b = document().builder();
    zipzi_spine::import_animation(&mut b, PART.into(), source.to_string(), &Default::default())
        .unwrap();
    b.freeze().unwrap().state
}
fn source() -> Value {
    json!({"skeleton":{"spine":"4.3.75-beta"},
        "bones":[{"name":"root"},{"name":"driver","parent":"root","x":-0.25},{"name":"lid","parent":"root"},{"name":"tip","parent":"lid","x":2}],
        "constraints":[{"type":"slider","name":"pose","animation":"target","time":-0.25}],
        "animations":{"target":{"bones":{"lid":{"translatex":[{"value":10},{"time":1,"value":20}]}}}}
    })
}
fn x(doc: &DocumentState) -> f64 {
    let rig = doc.prepared_rig().unwrap().unwrap();
    let w = rig.setup_worlds();
    assert_eq!(w[2].origin[0] + 2., w[3].origin[0]);
    w[2].origin[0]
}
#[test]
fn negative_manual_and_driven_time_and_zero_source_duration() {
    for (driven, looping, expected) in [
        (false, false, 0.),
        (false, true, 0.),
        (true, false, 10.),
        (true, true, 17.5),
    ] {
        let mut s = source();
        let c = &mut s["constraints"][0];
        c["loop"] = json!(looping);
        if driven {
            c["bone"] = json!("driver");
            c["property"] = json!("x");
        }
        assert_eq!(x(&load(&s)), expected);
        if driven && looping {
            s["animations"]["target"]["bones"]["lid"]["translatex"] = json!([{"value":13}]);
            assert_eq!(x(&load(&s)), 13.);
        }
    }
}

#[test]
fn bone_preroll_rejects_manual_slider_targets_without_changing_the_draft() {
    let mut s = source();
    // At -0.25s Spine 4.3 samples X=8. Dropping the first key would leave X=0.
    s["animations"]["target"]["bones"]["lid"]["translatex"] =
        json!([{"time":-1,"value":2},{"value":10},{"time":1,"value":20}]);
    for keyed in [false, true] {
        if keyed {
            s["constraints"][0]["time"] = json!(0);
            s["animations"]["main"] = json!({"slider":{"pose":{"time":[{"value":-0.25}]}}});
        }
        let mut draft = document().builder();
        let error = zipzi_spine::import_animation(
            &mut draft,
            PART.into(),
            s.to_string(),
            &Default::default(),
        )
        .err()
        .expect("manual time can sample the negative key interval");
        assert_eq!(error.code, "UNSUPPORTED_SPINE_FEATURE");
        assert!(error
            .message
            .contains("animations.target.bones.lid.translatex"));
        assert!(draft.freeze().unwrap().state.rig().is_none());
    }
}

#[test]
fn bone_preroll_is_safe_for_driven_sliders_and_unreferenced_clips() {
    let mut s = source();
    let keys = json!([{"time":-1,"value":2},{"value":10},{"time":1,"value":20}]);
    s["animations"]["other"] = json!({"bones":{"lid":{"translatex":keys}}});
    assert_eq!(x(&load(&s)), 0.);
    s["constraints"][0]["bone"] = json!("driver");
    s["constraints"][0]["property"] = json!("x");
    s["animations"]["target"]["bones"]["lid"]["translatex"] = keys;
    assert_eq!(x(&load(&s)), 10.);
    s["constraints"][0]["loop"] = json!(true);
    assert_eq!(x(&load(&s)), 17.5);
}

#[test]
fn time_and_mix_keys_sample_on_parent_clock_and_export() {
    let mut s = source();
    s["constraints"][0]["mix"] = json!(0);
    s["animations"]["main"] = json!({"slider":{"pose":{"time":[{"value":0},{"time":2}],"mix":[{"value":0.5},{"time":2}]}}});
    let doc = load(&s);
    let check = |doc: &DocumentState| {
        let rig = doc.prepared_rig().unwrap().unwrap();
        assert_eq!(x(doc), 0.);
        let id = doc
            .motion_order()
            .iter()
            .find(|id| doc.motion(id).unwrap().name == "main")
            .unwrap();
        let clip = zipzi_animation::skeletal::SkeletalClip::bind_motion(doc, id).unwrap();
        for (t, expected) in [(2., 20.), (1., 11.25), (0., 5.), (1., 11.25)] {
            let sample = clip.sample(t).unwrap();
            let pose = rig.pose_worlds(sample.pose(None)).unwrap();
            assert_eq!(pose[2].origin[0], expected);
        }
    };
    check(&doc);
    let exported = zipzi_spine::export::build(&doc).unwrap();
    check(&load(&serde_json::from_str(&exported.skeleton).unwrap()));
}
#[test]
fn mix_additive_first_key_and_scale_sign_preserve_incoming_components() {
    for (t, mix, add, x, scale) in [
        (0., 1., false, 30., 3.),
        (1., 0., false, 30., 3.),
        (1., 0.5, false, 22., -2.5),
        (1., 0.5, true, 32., 1.5),
    ] {
        let mut s = source();
        s["bones"][2]["x"] = json!(10.);
        let c = &mut s["constraints"][0];
        c["time"] = json!(t);
        c["mix"] = json!(mix);
        c["additive"] = json!(add);
        s["animations"]["target"]["bones"]["lid"] =
            json!({"translatex":[{"time":1,"value":4}],"scalex":[{"time":1,"value":-2}]});
        let d = load(&s);
        let r = d.prepared_rig().unwrap().unwrap();
        let mut locals = r.bone_tree().setup().to_vec();
        locals[2].x = 30.;
        locals[2].y = 5.;
        locals[2].scale_x = 3.;
        let worlds = r
            .pose_worlds(RigPoseInput {
                locals: Some(&locals),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(worlds[2].origin, [x, 5.]);
        assert_eq!(worlds[2].x_axis[0], scale);
    }
}
#[test]
fn each_slider_reads_only_preceding_writes_including_descendants() {
    let mut s = source();
    s["constraints"][0]["time"] = json!(0.5);
    s["animations"]["follow"] =
        json!({"bones":{"driver":{"translatey":[{},{"time":1,"value":100}]}}});
    s["constraints"].as_array_mut().unwrap().push(Value::Null);
    for (local, expected) in [(false, 17.), (true, 2.)] {
        s["constraints"][1] = json!({"type":"slider","name":"follow","animation":"follow","bone":"tip","property":"x","local":local,"scale":0.01});
        let value =
            |s: &Value| load(s).prepared_rig().unwrap().unwrap().setup_worlds()[1].origin[1];
        assert!((value(&s) - expected).abs() < 1e-5);
        s["constraints"].as_array_mut().unwrap().reverse();
        assert!((value(&s) - 2.).abs() < 1e-5);
        s["constraints"].as_array_mut().unwrap().reverse();
    }
}

#[test]
fn ik_slider_transform_use_one_order_and_one_current_pose() {
    let mut s = source();
    s["bones"].as_array_mut().unwrap().extend([
        json!({"name":"goal","parent":"root","x":-0.25,"y":5}),
        json!({"name":"copy","parent":"root","x":2}),
    ]);
    s["constraints"] = json!([
        {"type":"ik","name":"point","target":"goal","bones":["driver"]},
        {"type":"slider","name":"follow","animation":"target","bone":"driver","property":"rotate","local":true,"scale":1./180.},
        {"type":"transform","name":"copy","source":"lid","bones":["copy"],"mixX":0.5,
         "properties":{"x":{"to":{"x":{}}}}}
    ]);
    let doc = load(&s);
    let ids = doc.skeletal_constraint_order();
    for (reverse, input, x) in [(false, 90., 15.), (true, 0., 10.)] {
        let mut builder = doc.builder();
        if reverse {
            builder.move_skeletal_constraint(&ids[0], 1).unwrap();
        }
        let doc = builder.freeze().unwrap().state;
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose {
            function_trace: Some(Default::default()),
            ..Default::default()
        };
        let status = zipzi_core::FrameEvaluator::default().evaluate_rig_with_pose(
            &doc,
            &Default::default(),
            Default::default(),
            &mut Default::default(),
            &mut pose,
        );
        assert!(status.is_ok(), "{status:?}");
        let trace = pose.function_trace.unwrap();
        assert_eq!(trace.solvers.len(), 2);
        assert_eq!(trace.sliders.len(), 1);
        assert_eq!(trace.solvers[0].preceding_writes, usize::from(reverse));
        assert_eq!(trace.solvers[1].preceding_writes, 1);
        assert_eq!(trace.sliders[0].input, input);
        assert_eq!(trace.solvers[1].target.as_ref().unwrap().world.origin[0], x);
        assert_eq!(pose.worlds[3].origin[0], x + 2.);
        assert_eq!(pose.worlds[5].origin[0], (x + 2.) * 0.5);
        let prepared = doc.prepared_rig().unwrap().unwrap();
        assert_eq!(
            pose.worlds,
            prepared.pose_worlds(Default::default()).unwrap()
        );
        let input = zipzi_animation::playback::model_input(&doc).unwrap();
        let frozen = zipzi_animation::playback::prepare_model(&doc, input.clone(), None).unwrap();
        for model in [frozen, input.prepare().unwrap()] {
            let mut actor = model.instance();
            actor.sample(0.).unwrap();
            assert_eq!(actor.worlds(), pose.worlds, "reverse {reverse}");
        }
        let sources = doc
            .function_sources(&doc.rig().unwrap().bones[5].id)
            .unwrap();
        for id in ids {
            assert!(sources
                .iter()
                .any(|row| row.owner == *id || row.owner == format!("slider/{id}")));
        }
    }
}

#[test]
fn nested_slider_rebinds_after_an_ordinary_key_edit_and_rejects_target_deletion() {
    use zipzi_core::function::{FunctionArgument, FunctionEdit, FunctionValue, Unit};
    let mut s = source();
    s["constraints"][0]["time"] = json!(0.5);
    s["animations"]["child"] =
        json!({"bones":{"driver":{"translatey":[{"value":2},{"time":1,"value":6}]}}});
    let d = load(&s);
    let id = d.skeletal_motion_by_name("target").unwrap().id.clone();
    let mut child = d.skeletal_motion_by_name("child").unwrap().clone();
    let mut builder = d.builder();
    builder
        .edit_function_batch(vec![
            FunctionEdit::AddCall {
                owner: d.motion_source(&id).unwrap().function_id.clone(),
                id: "nested".into(),
                function: d.motion_source(&child.id).unwrap().function_id.clone(),
                arguments: vec![FunctionArgument {
                    port: "time".into(),
                    value: FunctionValue::Constant {
                        unit: Unit::Seconds,
                        value: 0.25,
                    },
                }],
            },
            FunctionEdit::ApplyPreset {
                owner: d.motion_source(&id).unwrap().function_id.clone(),
                call: "nested".into(),
                source_instance: Some(child.id.clone()),
                presets: None,
            },
        ])
        .unwrap();
    let nested = builder.freeze().unwrap().state;
    let driver =
        |doc: &DocumentState| doc.prepared_rig().unwrap().unwrap().setup_worlds()[1].origin[1];
    assert_eq!(driver(&nested), 3.);
    assert_eq!(x(&nested), 15.);
    let mut builder = nested.builder();
    std::sync::Arc::make_mut(&mut child.skeletal.as_mut().unwrap().channels).scalars[0]
        .curve
        .initial
        .value = 10.;
    builder.replace_authored_motion(child).unwrap();
    let edited = builder.freeze().unwrap().state;
    assert_eq!(driver(&edited), 9.);
    assert_eq!(driver(&nested), 3.);
    let mut builder = edited.builder();
    let result = builder
        .edit_motion(zipzi_core::document::MotionEdit::DeleteClip { clip: id })
        .and_then(|_| builder.freeze().map(|_| ()));
    assert!(result.is_err());
    assert_eq!(x(&edited), 15.);
}

#[test]
fn skin_enablement_and_unresolved_or_unsupported_targets_are_atomic() {
    let mut s = source();
    s["constraints"][0]["time"] = json!(0.5);
    s["constraints"][0]["skin"] = json!(true);
    s["skins"] = json!([{"name":"default","attachments":{}},{"name":"hat","slider":["pose"],"attachments":{}}]);
    let doc = load(&s);
    assert_eq!(x(&doc), 0.);
    let skin = doc
        .rig()
        .unwrap()
        .skins
        .iter()
        .find(|s| s.name == "hat")
        .unwrap();
    let w = doc
        .prepared_rig()
        .unwrap()
        .unwrap()
        .pose_worlds(RigPoseInput {
            skin_id: Some(&skin.id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(w[2].origin[0], 15.);
    for bad in ["missing", "invalid-property", "recursive"] {
        let mut s = source();
        match bad {
            "missing" => s["constraints"][0]["animation"] = json!("missing"),
            "invalid-property" => {
                s["constraints"][0]["bone"] = json!("driver");
                s["constraints"][0]["property"] = json!("z");
            }
            _ => s["animations"]["target"]["slider"] = json!({"pose":{"mix":[{}]}}),
        }
        let mut b = document().builder();
        let result =
            zipzi_spine::import_animation(&mut b, PART.into(), s.to_string(), &Default::default());
        assert!(result.is_err(), "{bad}");
        assert!(b.freeze().unwrap().state.rig().is_none());
    }
}

#[test]
fn slider_call_writes_later_time_and_mix_only_once() {
    use zipzi_core::{
        function::{slider_instance, FunctionDef},
        skeleton::ConstraintChannel as C,
    };
    let mut s = source();
    s["constraints"] = json!([
        {"type":"slider","name":"face","animation":"drive","time":0.5},
        {"type":"slider","name":"pose","animation":"target","time":0,"mix":0}
    ]);
    s["animations"]["drive"] = json!({"slider":{"pose":{
        "time":[{"value":0},{"time":1,"value":1}],
        "mix":[{"value":1}]
    }}});
    let verify = |doc: &DocumentState| {
        assert_eq!(x(doc), 15.);
        let constraint = &doc.rig().unwrap().constraints[1];
        let program = doc.function_snapshot().unwrap();
        let instance = &program.instances()[&slider_instance(&constraint.id)];
        let Some(FunctionDef::Composite(body)) = program.definition(&instance.function_id) else {
            panic!()
        };
        assert_eq!(
            body.calls[0].function_id,
            program.instances()[&constraint.target].function_id
        );
        let rig = doc.prepared_rig().unwrap().unwrap();
        assert!(rig.bone_constraint_effects(Default::default()).unwrap()[2].active);
        let mut result = zipzi_core::evaluation::EvaluatedRigPose {
            constraint_trace: Some(vec![]),
            ..Default::default()
        };
        let mut frame = zipzi_core::DrawableFrame::default();
        let status = zipzi_core::FrameEvaluator::default().evaluate_rig_with_pose(
            doc,
            &Default::default(),
            Default::default(),
            &mut frame,
            &mut result,
        );
        assert!(status.is_ok(), "{status:?}");
        assert_eq!(result.constraint_values[&constraint.id][&C::Time], 0.5);
        assert_eq!(result.constraint_values[&constraint.id][&C::Mix], 1.);
        assert_eq!(result.constraint_trace.unwrap().len(), 2);
        assert!(result.constraint_effects[2].active);
    };
    let doc = load(&s);
    verify(&doc);
    let exported = zipzi_spine::export::build(&doc).unwrap();
    verify(&load(&serde_json::from_str(&exported.skeleton).unwrap()));
    s["constraints"].as_array_mut().unwrap().reverse();
    assert_eq!(x(&load(&s)), 0.);
    s["constraints"].as_array_mut().unwrap().reverse();
    s["constraints"][0]["mix"] = json!(0);
    assert_eq!(x(&load(&s)), 0.);
    s["constraints"][0]["mix"] = json!(0.5);
    assert_eq!(x(&load(&s)), 6.25);
    s["constraints"][0] = json!({"type":"slider","name":"face","animation":"drive","bone":"driver","property":"x","scale":-2});
    assert_eq!(x(&load(&s)), 15.);
}

#[test]
fn slider_without_driver_ignores_an_inactive_first_bone() {
    for driven in [false, true] {
        for required in [false, true] {
            let mut s = source();
            s["bones"][0]["skin"] = json!(true);
            let c = &mut s["constraints"][0];
            c["time"] = json!(0.5);
            c["skin"] = json!(required);
            if driven {
                c["bone"] = json!("root");
                c["property"] = json!("x");
            }
            let doc = load(&s);
            let rig = doc.rig().unwrap();
            assert!(rig.skin_required.contains(&rig.bones[0].id));
            assert!(!rig.skin_required.contains(&rig.bones[2].id));
            let expected = if driven || required { 0. } else { 15. };
            assert_eq!(x(&doc), expected);
            let model = zipzi_animation::playback::model_input(&doc)
                .unwrap()
                .prepare()
                .unwrap();
            let mut instance = model.instance();
            instance.sample(0.).unwrap();
            let worlds = instance.worlds();
            assert_eq!(
                worlds[2].origin[0], expected,
                "driven {driven}, required {required}"
            );
            assert_eq!(worlds[3].origin[0], expected + 2.);
        }
    }
}

#[test]
fn bake_motion_call_roundtrip() {
    use zipzi_core::function::{Call, Export, FunctionDef};
    let mut s = source();
    s["slots"] = json!([{"name":"eye","bone":"lid"}]);
    s["animations"]["drive"] = s["animations"]["target"].clone();
    s["animations"]["drive"]["slots"] =
        json!({"eye":{"alpha":[{"value":0.25},{"time":1,"value":0.75}]}});
    s["animations"]["drive"]["slider"] =
        json!({"pose":{"mix":[{"value":0.2},{"time":1,"value":0.8}]}});
    s["animations"]["outer"] =
        json!({"bones":{"tip":{"translatey":[{"value":1},{"time":1,"value":3}]}}});
    let base = load(&s);
    let find = |name: &str| {
        base.motion_order()
            .iter()
            .find(|id| base.motion(id).unwrap().name == name)
            .unwrap()
            .clone()
    };
    let inner = find("drive");
    let outer = find("outer");
    let input = base.motion_source(&inner).unwrap().time.id.clone();
    let time = base.motion_source(&outer).unwrap().time.id.clone();
    let mut b = base.builder();
    b.edit_functions(|graph, _| {
        let source = graph.instances[&inner].clone();

        let instance = graph.instances.get_mut(&outer).unwrap();
        let FunctionDef::Composite(body) = graph.functions.get_mut(&instance.function_id).unwrap()
        else {
            panic!()
        };
        body.calls.push(Call {
            id: "nested".into(),
            function_id: source.function_id,
            weights: None,
            arguments: [(input, time.into())].into(),
        });
        for (index, mut app) in source.applications.into_iter().enumerate() {
            body.outputs.push(Export {
                id: format!("result{index}"),
                call_id: "nested".into(),
                output_id: app.output_id,
            });
            app.output_id = format!("result{index}");
            app.id = format!("apply{index}");
            instance.applications.push(app);
        }
        Ok(())
    })
    .unwrap();
    let doc = b.freeze().unwrap().state;
    assert!(zipzi_spine::export::build(&doc).is_err());
    let export = zipzi_spine::export::plan_with_baking(&doc, true, || true, || Ok(()))
        .unwrap()
        .unwrap();
    let labeled =
        zipzi_spine::export::plan_with_options(&doc, true, Some("4.2.43"), || true, || Ok(()))
            .unwrap()
            .unwrap();
    assert_eq!(
        export
            .skeleton
            .replacen(r#""spine":"4.3.26""#, r#""spine":"4.2.43""#, 1),
        labeled.skeleton
    );
    let json: Value = serde_json::from_str(&export.skeleton).unwrap();
    let keys = json["animations"]["outer"]["bones"]["lid"]["translatex"]
        .as_array()
        .unwrap();
    assert_eq!(keys.first().unwrap()["value"], 10.);
    assert_eq!(keys.last().unwrap()["value"], 20.);
    assert!(keys.len() > 2);
    let outer = &json["animations"]["outer"];
    assert_eq!(outer["slots"]["eye"]["alpha"][0]["value"], 0.25);
    assert!(outer["slider"]["pose"]["mix"].as_array().unwrap().len() > 2);
    let imported = load(&json);
    for t in [0., 0.5, 1.] {
        let sample = |d: &DocumentState| {
            zipzi_animation::skeletal::SkeletalClip::bind(d, "outer")
                .unwrap()
                .sample(t)
                .unwrap()
                .locals
        };
        assert_eq!(sample(&doc), sample(&imported));
    }
    assert!(zipzi_spine::export::build(&doc).is_err());
}

#[test]
fn version_label_does_not_convert_slider_data() {
    let doc = load(&source());
    let original = zipzi_spine::export::build(&doc).unwrap();
    let data: Value = serde_json::from_str(&original.skeleton).unwrap();
    assert_eq!(
        data["skeleton"]["spine"],
        zipzi_spine::export::automatic_version(&doc)
    );
    let labeled = zipzi_spine::export::plan_with_options(
        &doc,
        false,
        Some("4.2.107-beta"),
        || true,
        || Ok(()),
    )
    .unwrap()
    .unwrap();
    assert_eq!(original.format, labeled.format);
    assert_eq!(original.atlas, labeled.atlas);
    assert_eq!(original.images, labeled.images);
    assert_eq!(original.playback, labeled.playback);
    assert_eq!(
        original
            .skeleton
            .replacen("\"spine\":\"4.3.26\"", "\"spine\":\"4.2.107-beta\"", 1),
        labeled.skeleton
    );
}

#[test]
fn explicit_activation_and_native_cubic_survive_baked_export() {
    use zipzi_core::{
        document::{MotionCurve, MotionPoint},
        function::BeforeFirst,
    };
    let mut s = source();
    s["constraints"] = json!([]);
    s["animations"]["target"]["bones"]["lid"]["translatex"] =
        json!([{"time":0.25,"value":10},{"time":1,"value":20}]);
    let doc = load(&s);
    let mut b = doc.builder();
    let mut clip = doc.motion(&doc.motion_order()[0]).unwrap().clone();
    // Deliberately off-third X handles distinguish restricted time from
    // inverting the X component of a free cubic.
    clip.restricted_beziers = true;
    let channels = std::sync::Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
    let track = &mut channels.scalars[0];
    track.before_first = BeforeFirst::Evaluate;
    std::sync::Arc::make_mut(&mut track.curve.segments)[0].curve = MotionCurve::Bezier {
        control1: MotionPoint {
            time: 0.31,
            value: 10.,
        },
        control2: MotionPoint {
            time: 0.42,
            value: 20.,
        },
        preset: None,
    };
    b.replace_motion(clip).unwrap();
    let doc = b.freeze().unwrap().state;
    let err = zipzi_spine::export::build(&doc).err().unwrap();
    assert!(err.message.contains("0.25..1"), "{err:?}");
    let export = zipzi_spine::export::plan_with_baking(&doc, true, || true, || Ok(()))
        .unwrap()
        .unwrap();
    let json: Value = serde_json::from_str(&export.skeleton).unwrap();
    let keys = json["animations"]["target"]["bones"]["lid"]["translatex"]
        .as_array()
        .unwrap();
    assert_eq!(keys[0]["time"], 0.);
    assert_eq!(keys[0]["value"], 10.);
    assert_eq!(keys[1]["time"], 0.25);
    assert_eq!(keys.last().unwrap()["value"], 20.);
    assert!(keys.len() > 3);
    for key in &keys[2..] {
        let u = (key["time"].as_f64().unwrap() - 0.25) / 0.75;
        let expected = 10. + 10. * u * u * (3. - 2. * u);
        assert!((key["value"].as_f64().unwrap() - expected).abs() < 1e-4);
    }
}
