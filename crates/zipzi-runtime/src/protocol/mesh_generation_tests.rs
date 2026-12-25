// SPDX-License-Identifier: GPL-3.0-only
// Protocol regression cases from the Editor mesh service.
use super::*;
use crate::{JobState, JobValue, QuerySource, Runtime};
use serde_json::json;

fn generate(input: Value) -> Result<MeshGeometry, Status> {
    admit(input)?.run(|| true)
}

fn input(stage: &str) -> Value {
    json!({"width": 64, "height": 64, "stage": stage,
            "alpha_hex": (0..4096).map(|i| if (8..56).contains(&(i%64)) && (8..56).contains(&(i/64)) {"ff"} else {"00"}).collect::<String>(),
            "settings": {"edge_spacing": 12., "interior_spacing": 16., "clip_to_image": true}})
}
#[test]
fn remote_stages_and_all_fill_algorithms() {
    let edges = generate(input("edges")).unwrap();
    let original: MeshGeometry = edges;
    for algorithm in [
        "graded_poisson",
        "simple_triangles",
        "adaptive_quadtree",
        "triangle_fractal",
        "contour_paving",
    ] {
        let mut request = input("full");
        request["settings"]["fill_algorithm"] = json!(algorithm);
        let result = generate(request.clone()).unwrap();
        assert_eq!(result, generate(request).unwrap());
        let filled = generate(
            json!({"width":64,"height":64,"stage":"interior", "geometry": original,
                "settings":{"fill_algorithm":algorithm,"interior_spacing":12.}}),
        );
        let geometry = filled.unwrap();
        assert!(geometry.vertex_ids.len() >= original.vertex_ids.len());
        for (i, id) in original.vertex_ids.iter().enumerate() {
            let j = geometry.vertex_ids.iter().position(|v| v == id).unwrap();
            assert_eq!(geometry.positions[j], original.positions[i]);
        }
    }
}
#[test]
fn remote_rejects_invalid_payloads_without_panicking() {
    for patch in [
        json!({"stage":"invalid"}),
        json!({"alpha_hex":""}),
        json!({"width":0}),
        json!({"width":16384}),
        json!({"settings":{"edge_spacing":0.}}),
        json!({"settings":{"fill_algorithm":"unknown"}}),
        json!({"unknown":true}),
    ] {
        let mut request = input("full");
        request
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(generate(request).is_err());
    }
}

#[test]
fn failure_categories_and_minimum_spacing_are_explicit() {
    for field in ["edge_spacing", "interior_spacing"] {
        let mut request = input("full");
        request["settings"][field] = json!(2.);
        assert_eq!(generate(request).unwrap_err().code, "INVALID_ARGUMENT");
    }
    let mut empty = input("full");
    empty["alpha_hex"] = json!("00".repeat(4096));
    assert_eq!(generate(empty).unwrap_err().code, "MESH_EMPTY_FOREGROUND");
    let mut limited = input("full");
    limited["settings"]["max_vertices"] = json!(3);
    assert_eq!(generate(limited).unwrap_err().code, "MESH_GENERATION_LIMIT");
    assert_eq!(
        mesh_failure(MeshError::Geometry("invalid raster contour")).code,
        "MESH_GENERATION_FAILED"
    );
}

#[test]
fn detached_jobs_yield_the_host_and_preserve_exact_geometry() {
    let mut runtime = Runtime::default();
    let owner = runtime.register_client().unwrap();
    let reader = runtime.register_client().unwrap();
    let session = runtime
        .create_session(
            reader,
            "79000000-0000-4000-8000-000000000001",
            Default::default(),
        )
        .unwrap();
    let source = QuerySource::Published(runtime.subscribe(reader, session).unwrap().cursor);
    let edges = generate(input("edges")).unwrap();
    for request in [
        input("edges"),
        input("full"),
        json!({"width":64,"height":64,"stage":"interior","geometry":edges}),
    ] {
        let expected = generate(request.clone()).unwrap();
        let job = runtime.request_mesh_generation(owner, request).unwrap();
        assert!(runtime.task_bytes() > 0);
        let work = runtime.take_work(job).unwrap();
        assert_eq!(work.source(), None);
        assert_eq!(runtime.job(owner, job).unwrap().state, JobState::Running);
        std::thread::scope(|scope| {
            let (entered_tx, entered_rx) = std::sync::mpsc::channel();
            let (resume_tx, resume_rx) = std::sync::mpsc::channel();
            let worker = scope.spawn(move || {
                entered_tx.send(()).unwrap();
                if resume_rx.recv().is_err() {
                    return None;
                }
                Some(work.run())
            });
            entered_rx.recv().unwrap();
            assert_eq!(
                runtime
                    .query(reader, source, zipzi_contract::kernel_wire::Query::Summary)
                    .unwrap()["value"]["meshes"],
                0
            );
            resume_tx.send(()).unwrap();
            runtime.complete(worker.join().unwrap().unwrap()).unwrap();
        });
        let Some(Ok(JobValue::MeshGenerated(result))) = &runtime.job(owner, job).unwrap().result
        else {
            panic!("expected geometry")
        };
        assert_eq!(
            result.bytes(),
            serde_json::to_vec(&json!(expected)).unwrap()
        );
        assert!(runtime.task_bytes() > 0);
        let blob = runtime.read_job_blob(owner, job).unwrap();
        assert!(blob["source"].is_null());
        let blob = serde_json::from_value(blob["blob"].clone()).unwrap();
        runtime.release_job(owner, job).unwrap();
        assert!(runtime.task_bytes() > 0);
        runtime.release_blob(owner, blob).unwrap();
        assert_eq!(runtime.task_bytes(), 0);
    }
}

#[test]
fn detached_mesh_admission_counts_padded_wrap_on_thin_images() {
    let row = "00".repeat(4000) + &"ff".repeat(48) + &"00".repeat(4144);
    let request = json!({"width":8192, "height":4, "stage":"edges", "alpha_hex":row.repeat(4),
        "settings":{"wrap":64., "max_vertices":256}});
    let mut runtime = Runtime::new(crate::RuntimeLimits {
        task_bytes: 3 << 20,
        ..Default::default()
    });
    let client = runtime.register_client().unwrap();
    assert_eq!(
        runtime
            .request_mesh_generation(client, request.clone())
            .unwrap_err()
            .code,
        "BUDGET_EXCEEDED"
    );
    assert_eq!(runtime.task_bytes(), 0);
    for (wrap, scale) in [(0., 1.), (64., 16.)] {
        let mut smaller = request.clone();
        smaller["settings"]["wrap"] = json!(wrap);
        smaller["settings"]["unit_scale"] = json!(scale);
        let job = runtime.request_mesh_generation(client, smaller).unwrap();
        let work = runtime.take_work(job).unwrap();
        runtime.cancel_job(client, job).unwrap();
        runtime.complete(work.run()).unwrap();
        runtime.release_job(client, job).unwrap();
    }
    let mut runtime = Runtime::new(crate::RuntimeLimits {
        task_bytes: 12 << 20,
        ..Default::default()
    });
    let client = runtime.register_client().unwrap();
    let job = runtime.request_mesh_generation(client, request).unwrap();
    let work = runtime.take_work(job).unwrap();
    runtime.complete(work.run()).unwrap();
    assert_eq!(runtime.job(client, job).unwrap().state, JobState::Succeeded);
    runtime.release_job(client, job).unwrap();
    assert_eq!(runtime.task_bytes(), 0);
}

#[test]
fn detached_job_cancellation_and_disconnect_release_storage() {
    let mut runtime = Runtime::default();
    let owner = runtime.register_client().unwrap();
    let job = runtime
        .request_mesh_generation(owner, input("full"))
        .unwrap();
    let work = runtime.take_work(job).unwrap();
    runtime.cancel_job(owner, job).unwrap();
    runtime.complete(work.run()).unwrap();
    assert_eq!(runtime.job(owner, job).unwrap().state, JobState::Cancelled);
    runtime.release_job(owner, job).unwrap();
    assert_eq!(runtime.task_bytes(), 0);

    let completed = runtime
        .request_mesh_generation(owner, input("edges"))
        .unwrap();
    let finished = runtime.take_work(completed).unwrap().run();
    runtime.complete(finished).unwrap();
    let pending = runtime
        .request_mesh_generation(owner, input("full"))
        .unwrap();
    let work = runtime.take_work(pending).unwrap();
    runtime.release_client(owner);
    assert_eq!(runtime.outstanding_job_ids(), [pending]);
    runtime.complete(work.run()).unwrap();
    assert!(runtime.outstanding_job_ids().is_empty());
    assert_eq!(runtime.task_bytes(), 0);
}
