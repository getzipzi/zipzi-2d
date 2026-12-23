#![cfg(not(feature = "gpu-observation"))]

use zipzi_contract::{
    kernel_tasks::{SampleInput, SampleRequest},
    observation::ObservationView,
    render_export::*,
};
use zipzi_runtime::{JobValue, Runtime};

fn playback() -> (RenderScene, RenderSettings) {
    let scene = RenderScene::Playback {
        motions: vec![],
        expressions: vec![],
        inputs: vec![],
        physics: false,
        stabilized_start: false,
    };
    let render = RenderSettings {
        fps: RenderRate { num: 30, den: 1 },
        range: RenderRange::Seconds { start: 0., end: 1. },
        size: RenderSize::Pixels {
            width: 16,
            height: 16,
        },
        framing: RenderFraming::FixedRoi {
            rect: [0., 0., 1., 1.],
        },
        textures: Default::default(),
        exact_loop: false,
    };
    (scene, render)
}

#[test]
fn animation_render_plan_reports_a_missing_gpu_on_a_cpu_host() {
    let mut runtime = Runtime::default();
    let client = runtime.register_client().unwrap();
    let session = runtime
        .create_session(
            client,
            "79660000-0000-4000-8000-000000000001",
            Default::default(),
        )
        .unwrap();
    let source = runtime.read_snapshot(client, session).unwrap().source;
    let (scene, render) = playback();
    let job = runtime
        .request_render_plan(
            client,
            source,
            scene.clone(),
            render.clone(),
            RenderOutput::Frames { background: None },
        )
        .unwrap();
    let completion = runtime.take_work(job).unwrap().run();
    runtime.complete(completion).unwrap();
    let Some(Ok(JobValue::RenderPlan(plan))) = &runtime.job(client, job).unwrap().result else {
        panic!("expected a render plan");
    };
    assert_eq!(plan.time.frame_count, 30);
    assert!(!plan.supported);
    assert!(plan
        .issues
        .iter()
        .any(|issue| issue.blocking && issue.code == "GPU_UNAVAILABLE"));
    runtime.release_job(client, job).unwrap();

    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("frames");
    let job = runtime
        .request_render_animation(
            client,
            source,
            scene,
            render,
            RenderOutput::Frames { background: None },
            &destination,
            false,
        )
        .unwrap();
    let completion = runtime.take_work(job).unwrap().run();
    runtime.complete(completion).unwrap();
    assert_eq!(
        runtime
            .job(client, job)
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap_err()
            .code,
        "GPU_UNAVAILABLE"
    );
    assert!(!destination.exists());
}

#[test]
fn cpu_host_rejects_images_before_admission_and_keeps_sampling_usable() {
    let mut runtime = Runtime::default();
    let client = runtime.register_client().unwrap();
    let session = runtime
        .create_session(
            client,
            "79660000-0000-4000-8000-000000000001",
            Default::default(),
        )
        .unwrap();
    let before = runtime.read_snapshot(client, session).unwrap();
    let bytes = runtime.task_bytes();
    let view = ObservationView {
        texture_policy: Default::default(),
        width: 16,
        height: 16,
        roi: [0., 0., 1., 1.],
        padding_model: 0.,
        topology: None,
        quality: false,
        skin_weights: None,
        bones: None,
        diagnostics: None,
    };
    let input = SampleInput::Animation {
        times: vec![0., 0.25],
        motions: vec![],
        expressions: vec![],
        inputs: vec![],
        physics: false,
        stabilized_start: false,
    };
    let failure = runtime
        .request_observation(client, before.source, input.clone(), view)
        .unwrap_err();
    assert_eq!(failure.code, "UNSUPPORTED_OPERATION");
    assert_eq!(runtime.task_bytes(), bytes);
    assert!(runtime.next_work().is_none());
    let after = runtime.read_snapshot(client, session).unwrap();
    assert_eq!(after.source, before.source);
    assert_eq!(after.snapshot.content_id(), before.snapshot.content_id());

    let job = runtime
        .request_samples(
            client,
            before.source,
            SampleRequest {
                function_target: None,
                input,
                queries: vec![],
                quality: false,
                skin_weights: None,
                bones: None,
            },
        )
        .unwrap();
    while let Some(work) = runtime.next_work() {
        runtime.complete(work.run()).unwrap();
    }
    let result = runtime.job(client, job).unwrap().result.as_ref().unwrap();
    let JobValue::Read(result) = result.as_ref().unwrap() else {
        panic!("expected a read result");
    };
    assert_eq!(result.source, before.source);
    let value: serde_json::Value = serde_json::from_slice(result.bytes()).unwrap();
    let frames = value["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 2);
    assert!(frames.iter().all(|frame| frame["animation"].is_object()));
    runtime.release_job(client, job).unwrap();
    assert_eq!(runtime.task_bytes(), bytes);
}

#[test]
fn render_budget_tracks_headroom_outstanding_leases_and_manual_limits() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use zipzi_contract::{observation::ObservationTexturePolicy, render_export::*};
    use zipzi_runtime::RuntimeLimits;

    let free = Arc::new(AtomicUsize::new(3 << 30));
    let limits = RuntimeLimits {
        task_bytes: 2 << 30,
        ..Default::default()
    };
    let mut rt = Runtime::with_system_headroom(limits, {
        let free = free.clone();
        move || free.load(Ordering::Relaxed)
    });
    let client = rt.register_client().unwrap();
    let session = rt
        .create_session(
            client,
            "79660000-0000-4000-8000-000000000001",
            Default::default(),
        )
        .unwrap();
    let source = rt.read_snapshot(client, session).unwrap().source;
    let plan = |rt: &mut Runtime, textures| {
        let (scene, mut render) = playback();
        render.textures = textures;
        let job = rt
            .request_render_plan(
                client,
                source,
                scene,
                render,
                RenderOutput::Frames { background: None },
            )
            .unwrap();
        let available = rt.transfer_budget().available_bytes();
        let work = rt.take_work(job).unwrap();
        rt.complete(work.run()).unwrap();
        let Some(Ok(JobValue::RenderPlan(result))) = &rt.job(client, job).unwrap().result else {
            panic!("missing render plan")
        };
        let budget = result.textures.as_ref().unwrap().effective_max_rgba_bytes;
        rt.release_job(client, job).unwrap();
        (budget, available as u64)
    };
    assert_eq!(rt.limits().task_bytes, 2 << 30);
    assert!(rt.reserve_transfer((2 << 30) + 1).is_err());
    let (full, available) = plan(&mut rt, Default::default());
    assert_eq!(full, available);
    assert!(full > 512 << 20);
    let other = rt.reserve_transfer(64 << 20).unwrap();
    free.store(1 << 30, Ordering::Relaxed);
    let (reduced, available) = plan(&mut rt, Default::default());
    assert_eq!(reduced, available);
    assert_eq!(full - reduced, (1 << 30) + (64 << 20));
    assert_eq!(
        plan(
            &mut rt,
            ObservationTexturePolicy::FitBudget {
                max_rgba_bytes: 128 << 20
            }
        )
        .0,
        128 << 20
    );
    drop(other);
    free.store(3 << 30, Ordering::Relaxed);
    assert_eq!(plan(&mut rt, Default::default()).0, full);
    assert_eq!(rt.task_bytes(), 0);
}
