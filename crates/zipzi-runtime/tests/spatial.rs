use zipzi_contract::kernel_tasks::{SampleInput, SampleRequest};
use zipzi_runtime::*;
use zipzi_sdk::{ObjectTarget as T, SpatialQuery as Q};

fn id(n: u32) -> String {
    format!("79650000-0000-4000-8000-{n:012x}")
}
fn fixture() -> (Runtime, ClientId, Version) {
    let mut rt = Runtime::default();
    let c = rt.register_client().unwrap();
    let s = rt
        .create_session(c, &id(1), zipzi_core::ModelSetup::default())
        .unwrap();
    let version = rt.subscribe(c, s).unwrap().cursor;
    let draft = rt.begin_draft(c, version).unwrap();
    let (draft, _) = rt
        .batch(c, draft, |e| {
            e.create_part(zipzi_core::Part {
                id: id(4),
                runtime_id: id(4),
                name: "Part".into(),
                ..Default::default()
            })?;
            for n in [2, 3] {
                e.create_mesh(zipzi_core::Mesh {
                    id: id(n),
                    runtime_id: id(n),
                    name: format!("Mesh{n}"),
                    part_id: id(4),
                    vertex_ids: vec![10, 20, 30],
                    base_positions: vec![
                        zipzi_core::Vec2::new(0., 0.),
                        zipzi_core::Vec2::new(1., 0.),
                        zipzi_core::Vec2::new(0., 1.),
                    ],
                    uvs: vec![
                        zipzi_core::Vec2::new(0., 0.),
                        zipzi_core::Vec2::new(1., 0.),
                        zipzi_core::Vec2::new(0., 1.),
                    ],
                    triangles: vec![[10, 20, 30]],
                    ..Default::default()
                })?;
            }
            Ok(())
        })
        .unwrap();
    let publication = rt.publish(c, draft, "Geometry").unwrap();
    (rt, c, publication.version)
}
fn queries() -> Vec<Q> {
    vec![
        Q::Bounds {
            targets: vec![T::Part(id(4))],
            include_hidden: false,
        },
        Q::Hits {
            point: [0.25, 0.25],
            include_hidden: false,
            details: true,
            max_candidates: 1,
        },
    ]
}

#[test]
fn clip_and_playback_use_effective_opacity_without_changing_geometry() {
    use zipzi_contract::kernel_tasks::MotionTimeUnit;
    use zipzi_core::document::{SceneCreate, SceneEdit, SceneFieldValue};
    let (mut rt, client, before) = fixture();
    let source = rt.read_snapshot(client, before.session).unwrap();
    let clip = id(5);
    let motion = serde_json::json!({
        "Version": 3,
        "Meta": {"Duration":1,"Fps":30,"Loop":false,"AreBeziersRestricted":true,
            "CurveCount":2,"TotalSegmentCount":4,"TotalPointCount":6,"UserDataCount":0,
            "TotalUserDataSize":0,"FadeInTime":0,"FadeOutTime":0},
        "Curves": [
            {"Target":"Model","Id":"Opacity","Segments":[0,1,0,0.5,0.5,0,0.75,0,0,1,0]},
            {"Target":"PartOpacity","Id":id(4),"Segments":[0,0.5,0,1,0.5]}
        ]
    });
    let imported = zipzi_project::import_motion3(
        source.snapshot.document(),
        &clip,
        "Opacity",
        &motion.to_string(),
    )
    .unwrap();
    let draft = rt.begin_draft(client, before).unwrap();
    let (draft, _) = rt
        .batch(client, draft, |commands| {
            let group = id(6);
            commands.edit_scene(
                SceneEdit::Create {
                    id: group.clone(),
                    name: "Masked group".into(),
                    object: SceneCreate::Offscreen,
                    part_id: Some(id(4)),
                    parent_id: None,
                    before: None,
                    deformation_before: None,
                },
                Default::default(),
                &Default::default(),
            )?;
            commands.edit_scene(
                SceneEdit::Patch {
                    id: group,
                    expected: SceneFieldValue::Masks(vec![]),
                    value: SceneFieldValue::Masks(vec![id(3)]),
                    clear_glue_pairs: false,
                },
                Default::default(),
                &Default::default(),
            )?;
            commands.create_motion(imported.candidate.motion(&clip).unwrap().clone())
        })
        .unwrap();
    let source = QuerySource::Published(
        rt.publish(client, draft, "Animate opacity")
            .unwrap()
            .version,
    );
    for input in [
        SampleInput::Clip {
            selection: None,
            clip: clip.clone(),
            times: vec![0.5, 0.9],
            unit: MotionTimeUnit::Seconds,
        },
        SampleInput::Animation {
            times: vec![31. / 60., 0.9],
            motions: vec![(clip.clone(), 0.)],
            expressions: vec![],
            inputs: vec![],
            physics: false,
            stabilized_start: false,
        },
    ] {
        let mut queries = queries();
        queries.push(Q::Hits {
            point: [0.25, 0.25],
            include_hidden: true,
            details: false,
            max_candidates: 2,
        });
        let mut sample = request(input, queries);
        sample.quality = true;
        let job = rt.request_samples(client, source, sample).unwrap();
        let response = finish(&mut rt, client, job).unwrap();
        let result: serde_json::Value = serde_json::from_slice(response.bytes()).unwrap();
        let frames = result["frames"].as_array().unwrap();
        let opacity = frames[0]["spatial"][1]["value"]["hits"][0]["opacity"]
            .as_f64()
            .unwrap();
        let model = frames[0]["animation"]["model_opacity"].as_f64().unwrap();
        let drawable = frames[0]["geometry"]["drawables"][0]["opacity"]
            .as_f64()
            .unwrap();
        assert_eq!(frames[0]["geometry"]["offscreens"][0]["masks"][0], id(3));
        assert!((model - 0.5).abs() < 0.03, "model opacity {model}");
        assert!(
            (opacity - drawable * model).abs() < 0.00001,
            "hit {opacity}, mesh {drawable}, model {model}"
        );
        assert!(
            frames[1]["geometry"]["drawables"][0]["opacity"]
                .as_f64()
                .unwrap()
                > 0.
        );
        assert_eq!(
            frames[1]["spatial"][0]["value"]["empty_reason"],
            "filtered_out"
        );
        assert_eq!(frames[1]["spatial"][1]["value"]["total"], 0);
        assert_eq!(frames[1]["spatial"][2]["value"]["total"], 2);
        assert_eq!(frames[1]["quality"][0]["visible"], false);
    }
}
fn finish(rt: &mut Runtime, c: ClientId, job: JobId) -> Result<ReadResult> {
    while !rt.job(c, job).unwrap().state.is_terminal() {
        let work = rt.take_work(job).unwrap();
        rt.complete(work.run()).unwrap();
    }
    let result = rt.job(c, job).unwrap().result.clone().unwrap();
    rt.release_job(c, job).unwrap();
    match result? {
        JobValue::Read(value) => Ok(value),
        _ => panic!("expected spatial sample result"),
    }
}

fn request(input: SampleInput, queries: Vec<Q>) -> SampleRequest {
    SampleRequest {
        function_target: None,
        input,
        queries,
        quality: false,
        skin_weights: None,
        bones: None,
    }
}
fn parameters(count: usize) -> SampleInput {
    SampleInput::Parameters {
        values: vec![Default::default(); count],
    }
}

#[test]
fn frozen_geometry_bounds_triangle_identity_and_metadata_do_not_follow_newer_edits() {
    let (mut rt, c, before) = fixture();
    let source = QuerySource::Published(before);
    let job = rt
        .request_samples(c, source, request(parameters(2), queries()))
        .unwrap();
    let draft = rt.begin_draft(c, before).unwrap();
    let (draft, _) = rt
        .batch(c, draft, |e| {
            e.rename(zipzi_sdk::NameTarget::Mesh(&id(3)), "New".into())
        })
        .unwrap();
    let receipt = rt.publish(c, draft, "New name").unwrap();
    let result = finish(&mut rt, c, job).unwrap();
    assert_eq!(result.source, source);
    let batch: serde_json::Value = serde_json::from_slice(result.bytes()).unwrap();
    let frames = batch["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 2);
    for frame in frames {
        let results = frame["spatial"].as_array().unwrap();
        assert_eq!(results[0]["kind"], "bounds");
        let bounds = &results[0]["value"];
        assert_eq!(bounds["model_bounds"], serde_json::json!([0., 0., 1., 1.]));
        assert_eq!(bounds["mesh_ids"], serde_json::json!([id(2), id(3)]));
        assert_eq!(results[1]["kind"], "hits");
        let hits = &results[1]["value"];
        assert_eq!(hits["total"], 2);
        assert_eq!(hits["truncated"], true);
        let hit = &hits["hits"][0];
        assert_eq!(hit["name"], "Mesh3");
        assert_eq!(hit["part_path"], serde_json::json!([id(4)]));
        assert_eq!(
            hit["triangles"][0]["vertex_ids"],
            serde_json::json!([10, 20, 30])
        );
        assert_eq!(
            hit["triangles"][0]["barycentric"],
            serde_json::json!([0.5, 0.25, 0.25])
        );
        assert_eq!(hit["triangles"][0]["uv"], serde_json::json!([0.25, 0.25]));
    }
    assert_eq!(receipt.history.undo_steps, 2);
}
#[test]
fn invalid_spatial_query_preserves_draft_and_a_valid_animation_sample_can_follow() {
    let (mut rt, c, before) = fixture();
    let draft = rt.begin_draft(c, before).unwrap();
    let source = QuerySource::Draft(draft);
    let input = SampleInput::Animation {
        times: vec![0.5],
        motions: vec![],
        expressions: vec![],
        inputs: vec![],
        physics: false,
        stabilized_start: false,
    };
    let invalid = vec![Q::Bounds {
        targets: vec![T::Mesh(id(99))],
        include_hidden: true,
    }];
    let job = rt
        .request_samples(c, source, request(input.clone(), invalid))
        .unwrap();
    assert_eq!(finish(&mut rt, c, job).unwrap_err().code, "MISSING_MESH");
    assert_eq!(rt.read_draft(c, draft).unwrap().source, source);
    let job = rt
        .request_samples(c, source, request(input, queries()))
        .unwrap();
    let result = finish(&mut rt, c, job).unwrap();
    assert_eq!(result.source, source);
    let value: serde_json::Value = serde_json::from_slice(result.bytes()).unwrap();
    assert_eq!(value["frames"][0]["animation"]["time"], 0.5);
    assert_eq!(value["frames"][0]["spatial"].as_array().unwrap().len(), 2);
    let after = rt.subscribe(c, before.session).unwrap();
    assert_eq!(after.cursor, before);
    assert_eq!(after.history.undo_steps, 1);
}

#[test]
fn selection_admission_and_cancel_release_frozen_work_without_side_effects() {
    let (mut rt, c, before) = fixture();
    let source = QuerySource::Published(before);
    let baseline = rt.task_bytes();
    assert_eq!(
        rt.request_samples(
            c,
            source,
            request(parameters(1), vec![queries()[1].clone(); 65])
        )
        .unwrap_err()
        .code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(
        rt.request_samples(c, source, request(parameters(0), queries()))
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(rt.task_bytes(), baseline);
    for _ in 0..100 {
        let job = rt
            .request_samples(c, source, request(parameters(1), queries()))
            .unwrap();
        rt.cancel_job(c, job).unwrap();
        assert_eq!(finish(&mut rt, c, job).unwrap_err().code, "CANCELLED");
        assert_eq!(rt.task_bytes(), baseline);
    }
    assert_eq!(rt.read_snapshot(c, before.session).unwrap().source, source);
}
