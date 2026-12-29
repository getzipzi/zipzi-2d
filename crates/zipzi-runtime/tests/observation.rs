#![cfg(feature = "gpu-observation")]

use serde_json::Value;
use zipzi_contract::{
    kernel_commands::{Command, ImageInput},
    kernel_tasks::SampleInput,
    observation::ObservationView,
};
use zipzi_core::Vec2;
use zipzi_runtime::*;

fn id(n: u32) -> String {
    format!("79660000-0000-4000-8000-{n:012x}")
}

fn view() -> ObservationView {
    ObservationView {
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
    }
}

fn replace(rgba: [u8; 4]) -> Command {
    Command::ReplaceImage {
        id: id(2),
        input: ImageInput::Rgba {
            width: 1,
            height: 1,
            bytes: rgba.to_vec(),
        },
    }
}

fn fixture(limits: RuntimeLimits) -> (Runtime, ClientId, Version) {
    let mut rt = Runtime::new(limits);
    let client = rt.register_client().unwrap();
    let session = rt
        .create_session(client, &id(1), Default::default())
        .unwrap();
    let version = rt.subscribe(client, session).unwrap().cursor;
    let draft = rt.begin_draft(client, version).unwrap();
    let (draft, _) = rt
        .commands(
            client,
            draft,
            vec![
                Command::CreateAsset {
                    id: id(2),
                    name: "Red".into(),
                },
                replace([255, 0, 0, 255]),
            ],
        )
        .unwrap();
    let (draft, ()) = rt
        .batch(client, draft, |c| {
            c.create_mesh(zipzi_sdk::rectangle_mesh(
                &id(3),
                "Quad",
                &id(2),
                Vec2::default(),
                Vec2::new(1., 1.),
            )?)
        })
        .unwrap();
    let version = rt.publish(client, draft, "Fixture").unwrap().version;
    (rt, client, version)
}

fn params(count: usize) -> SampleInput {
    SampleInput::Parameters {
        values: vec![Default::default(); count],
    }
}

fn finish(rt: &mut Runtime, client: ClientId, job: JobId) -> ReadResult {
    let work = rt.take_work(job).unwrap();
    rt.complete(work.run()).unwrap();
    let result = rt
        .job(client, job)
        .unwrap()
        .result
        .clone()
        .unwrap()
        .unwrap();
    rt.release_job(client, job).unwrap();
    let JobValue::Read(result) = result else {
        panic!("expected observation")
    };
    result
}

fn frames(result: &ReadResult) -> Vec<(Value, [u8; 4])> {
    let mut rest = result.bytes();
    let mut frames = Vec::new();
    while !rest.is_empty() {
        let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let header: Value = serde_json::from_slice(&rest[4..4 + length]).unwrap();
        rest = &rest[4 + length..];
        let png_bytes = header["png_bytes"].as_u64().unwrap() as usize;
        let png = &rest[..png_bytes];
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        let decoded = zipzi_core::image::decode_png(png).unwrap();
        let index = (8 * 16 + 8) * 4;
        assert_eq!((decoded.width, decoded.height), (16, 16));
        frames.push((header, decoded.rgba[index..index + 4].try_into().unwrap()));
        rest = &rest[png_bytes..];
    }
    frames
}

#[test]
#[ignore = "requires a GPU"]
fn render_plan_rejects_invalid_playback_with_fixed_framing() {
    use zipzi_contract::render_export::*;
    let (mut rt, client, version) = fixture(Default::default());
    let job = rt
        .request_render_plan(
            client,
            QuerySource::Published(version),
            RenderScene::Playback {
                motions: vec![(id(99), 0.)],
                expressions: vec![],
                inputs: vec![],
                physics: false,
                stabilized_start: false,
            },
            RenderSettings {
                fps: RenderRate { num: 30, den: 1 },
                range: RenderRange::Seconds { start: 0., end: 1. },
                framing: RenderFraming::FixedRoi {
                    rect: [0., 0., 1., 1.],
                },
                size: RenderSize::Pixels {
                    width: 32,
                    height: 32,
                },
                textures: Default::default(),
                exact_loop: false,
            },
            RenderOutput::Frames { background: None },
        )
        .unwrap();
    let work = rt.take_work(job).unwrap();
    rt.complete(work.run()).unwrap();
    let Some(Ok(JobValue::RenderPlan(plan))) = &rt.job(client, job).unwrap().result else {
        panic!("expected a render plan");
    };
    assert!(!plan.supported);
    assert!(plan
        .issues
        .iter()
        .any(|issue| issue.blocking && issue.code == "ANIMATION_SAMPLE"));
}

#[test]
#[ignore = "requires a GPU"]
fn render_sequence_retains_frozen_draws_and_protects_managed_destination() {
    use zipzi_contract::render_export::*;
    use zipzi_core::document::{MotionContainer, MotionEdit};
    let (mut rt, client, version) = fixture(Default::default());
    let draft = rt.begin_draft(client, version).unwrap();
    let (draft, _) = rt
        .commands(
            client,
            draft,
            vec![Command::Motion {
                edit: MotionEdit::Create {
                    id: id(4),
                    name: "Clip".into(),
                    registration_id: id(5),
                    destination: MotionContainer::Root,
                },
            }],
        )
        .unwrap();
    let source = QuerySource::Draft(draft);
    let scene = RenderScene::Clip { clip: id(4) };
    let render = RenderSettings {
        fps: RenderRate { num: 30, den: 1 },
        range: RenderRange::AuthorFrames { start: 0, end: 2 },
        framing: RenderFraming::FixedRoi {
            rect: [0., 0., 1., 1.],
        },
        size: RenderSize::Pixels {
            width: 16,
            height: 16,
        },
        textures: Default::default(),
        exact_loop: false,
    };
    let complete = |rt: &mut Runtime, job| {
        let completion = rt.take_work(job).unwrap().run();
        rt.complete(completion).unwrap();
        let result = rt.job(client, job).unwrap().result.clone().unwrap();
        rt.release_job(client, job).unwrap();
        result
    };
    let plan = rt
        .request_render_plan(
            client,
            source,
            scene.clone(),
            render.clone(),
            RenderOutput::Frames { background: None },
        )
        .unwrap();
    let JobValue::RenderPlan(plan) = complete(&mut rt, plan).unwrap() else {
        panic!("expected plan");
    };
    assert!(plan.supported, "{:?}", plan.issues);
    assert_eq!(plan.time.frame_count, 2);
    let observed = rt
        .request_observation(
            client,
            source,
            SampleInput::Clip {
                selection: None,
                clip: id(4),
                unit: zipzi_contract::kernel_tasks::MotionTimeUnit::Frames,
                times: vec![0., 1.],
            },
            view(),
        )
        .unwrap();
    let observed = frames(&finish(&mut rt, client, observed));
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("sequence");
    let enqueue = |rt: &mut Runtime, source, overwrite| {
        rt.request_render_animation(
            client,
            source,
            scene.clone(),
            render.clone(),
            RenderOutput::Frames { background: None },
            &destination,
            overwrite,
        )
    };
    let job = enqueue(&mut rt, source, true).unwrap();
    std::fs::create_dir(&destination).unwrap();
    assert_eq!(
        complete(&mut rt, job).unwrap_err().code,
        "DESTINATION_EXISTS"
    );
    std::fs::remove_dir(&destination).unwrap();
    let job = enqueue(&mut rt, source, false).unwrap();
    assert_eq!(
        enqueue(&mut rt, source, false).unwrap_err().code,
        "PROJECT_BUSY"
    );
    let (next, _) = rt
        .commands(client, draft, vec![replace([0, 255, 0, 255])])
        .unwrap();
    let next = QuerySource::Published(rt.publish(client, next, "Green").unwrap().version);
    let JobValue::RenderFinished(receipt) = complete(&mut rt, job).unwrap() else {
        panic!("expected frames");
    };
    assert!(receipt.published);
    assert_eq!(receipt.plan.source, source);
    for (index, (_, color)) in observed.iter().enumerate() {
        let data = std::fs::read(destination.join(format!("frame-{index:06}.png"))).unwrap();
        assert!(data.windows(4).any(|tag| tag == b"sRGB"));
        let decoded = zipzi_core::image::decode_png(&data).unwrap();
        assert_eq!(
            decoded.rgba[(8 * 16 + 8) * 4..(8 * 16 + 8) * 4 + 4],
            color[..]
        );
    }
    assert_eq!(
        enqueue(&mut rt, next, false).unwrap_err().code,
        "DESTINATION_EXISTS"
    );
    let job = enqueue(&mut rt, next, true).unwrap();
    complete(&mut rt, job).unwrap();
    let green = std::fs::read(destination.join("frame-000000.png")).unwrap();
    assert_eq!(
        &zipzi_core::image::decode_png(&green).unwrap().rgba[(8 * 16 + 8) * 4..][..4],
        &[0, 255, 0, 255]
    );
    std::fs::write(destination.join("unrelated.txt"), "keep me").unwrap();
    let job = enqueue(&mut rt, next, true).unwrap();
    assert_eq!(
        complete(&mut rt, job).unwrap_err().code,
        "UNMANAGED_DESTINATION"
    );
    assert_eq!(
        std::fs::read(destination.join("frame-000000.png")).unwrap(),
        green
    );
    assert_eq!(
        std::fs::read_to_string(destination.join("unrelated.txt")).unwrap(),
        "keep me"
    );
}

#[test]
#[ignore = "requires a GPU"]
fn animation_export_auto_fit_excludes_transparent_texture_margins() {
    use zipzi_contract::render_export::*;
    use zipzi_core::document::{MotionContainer, MotionEdit};

    let (mut rt, client, version) = fixture(Default::default());
    let draft = rt.begin_draft(client, version).unwrap();
    let mut bytes = vec![0; 16 * 16 * 4];
    for y in 2..6 {
        for x in 9..13 {
            bytes[(y * 16 + x) * 4..][..4].copy_from_slice(&[255, 0, 0, 255]);
        }
    }
    let (draft, _) = rt
        .commands(
            client,
            draft,
            vec![
                Command::ReplaceImage {
                    id: id(2),
                    input: ImageInput::Rgba {
                        width: 16,
                        height: 16,
                        bytes,
                    },
                },
                Command::Motion {
                    edit: MotionEdit::Create {
                        id: id(4),
                        name: "Clip".into(),
                        registration_id: id(5),
                        destination: MotionContainer::Root,
                    },
                },
            ],
        )
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("frames");
    let job = rt
        .request_render_animation(
            client,
            QuerySource::Draft(draft),
            RenderScene::Clip { clip: id(4) },
            RenderSettings {
                fps: RenderRate { num: 30, den: 1 },
                range: RenderRange::AuthorFrames { start: 0, end: 2 },
                framing: RenderFraming::AutoFit { padding_model: 0. },
                size: RenderSize::Density {
                    pixels_per_unit: 201.,
                },
                textures: Default::default(),
                exact_loop: false,
            },
            RenderOutput::Frames { background: None },
            &destination,
            false,
        )
        .unwrap();
    let work = rt.take_work(job).unwrap();
    rt.complete(work.run()).unwrap();
    let result = rt
        .job(client, job)
        .unwrap()
        .result
        .clone()
        .unwrap()
        .unwrap();
    let JobValue::RenderFinished(receipt) = result else {
        panic!("expected render receipt");
    };
    let view = receipt.plan.view.unwrap();
    let [left, bottom, right, top] = view.roi;
    assert!(
        left > 0.5 && right < 0.9 && bottom > 0.55 && top < 0.95,
        "{view:?}"
    );
    assert!(view.width < 70 && view.height < 70, "{view:?}");
    assert!((view.pixels_per_unit - 201.).abs() < 0.001);
    let png = std::fs::read(destination.join("frame-000000.png")).unwrap();
    let decoded = zipzi_core::image::decode_png(&png).unwrap();
    assert_eq!((decoded.width, decoded.height), (view.width, view.height));
    assert!(decoded.rgba.chunks_exact(4).any(|pixel| pixel[3] == 255));
}

#[test]
#[ignore = "requires GPU; run --test observation -- --include-ignored"]
fn frozen_formal_and_candidate_images_never_mix_texture_replacements() {
    let (mut rt, client, version) = fixture(Default::default());
    let source = QuerySource::Published(version);
    let job = rt
        .request_observation(client, source, params(2), view())
        .unwrap();
    let draft = rt.begin_draft(client, version).unwrap();
    let (draft, _) = rt
        .commands(client, draft, vec![replace([0, 255, 0, 255])])
        .unwrap();
    let green = rt.publish(client, draft, "Green").unwrap();
    let result = finish(&mut rt, client, job);
    assert_eq!(result.source, source);
    let formal = frames(&result);
    assert_eq!(formal.len(), 2);
    assert!(formal.iter().all(|(header, color)| {
        header["source"] == serde_json::to_value(source).unwrap() && *color == [255, 0, 0, 255]
    }));
    let header = &formal[0].0;
    assert_eq!(header["view"]["scale"], 16.);
    assert_eq!(header["view"]["offset"], serde_json::json!([0., 16.]));
    let textures = header["texture_report"]["textures"].as_array().unwrap();
    assert_eq!(textures.len(), 1);
    let draft = rt.begin_draft(client, green.version).unwrap();
    let (draft, _) = rt
        .commands(client, draft, vec![replace([0, 0, 255, 255])])
        .unwrap();
    let source = QuerySource::Draft(draft);
    let job = rt
        .request_observation(client, source, params(1), view())
        .unwrap();
    let (draft, _) = rt
        .commands(client, draft, vec![replace([255, 255, 0, 255])])
        .unwrap();
    rt.cancel_draft(client, draft.draft).unwrap();
    let result = finish(&mut rt, client, job);
    assert_eq!(result.source, source);
    let candidate = frames(&result);
    assert_eq!(candidate[0].1, [0, 0, 255, 255]);
    assert_ne!(
        textures[0]["render_rgba_hash"],
        candidate[0].0["texture_report"]["textures"][0]["render_rgba_hash"]
    );
    assert_eq!(
        rt.subscribe(client, version.session)
            .unwrap()
            .history
            .undo_steps,
        2
    );
}

#[test]
#[ignore = "requires GPU; run --test observation -- --include-ignored"]
fn animation_images_use_the_captured_source_without_changing_history() {
    let (mut rt, client, version) = fixture(Default::default());
    let source = QuerySource::Published(version);
    let input = SampleInput::Animation {
        times: vec![0., 0.25, 0.],
        motions: vec![],
        expressions: vec![],
        inputs: vec![],
        physics: false,
        stabilized_start: false,
    };
    let job = rt
        .request_observation(client, source, input, view())
        .unwrap();
    let draft = rt.begin_draft(client, version).unwrap();
    let (draft, _) = rt
        .commands(client, draft, vec![replace([0, 255, 0, 255])])
        .unwrap();
    let green = rt.publish(client, draft, "Green").unwrap();
    let result = finish(&mut rt, client, job);
    assert_eq!(result.source, source);
    let frames = frames(&result);
    assert_eq!(frames.len(), 3);
    assert!(frames.iter().all(|(_, color)| *color == [255, 0, 0, 255]));
    let after = rt.subscribe(client, version.session).unwrap();
    assert_eq!(after.cursor, green.version);
    assert_eq!(after.history.undo_steps, 2);
}

#[test]
fn invalid_and_cancelled_observations_keep_the_source_and_release_budget() {
    let (mut rt, client, version) = fixture(RuntimeLimits {
        task_bytes: 384 << 20,
        ..Default::default()
    });
    let source = QuerySource::Published(version);
    let before = rt.task_bytes();
    assert!(rt
        .request_observation(client, source, params(65), view())
        .is_err());
    assert!(rt
        .request_observation(
            client,
            source,
            params(1),
            ObservationView {
                roi: [0.; 4],
                ..view()
            }
        )
        .is_err());
    assert_eq!(
        rt.request_observation(
            client,
            source,
            params(64),
            ObservationView {
                width: 4096,
                height: 4096,
                ..view()
            }
        )
        .unwrap_err()
        .code,
        "BUDGET_EXCEEDED"
    );
    for _ in 0..100 {
        let job = rt
            .request_observation(client, source, params(1), view())
            .unwrap();
        assert!(rt.task_bytes() > before);
        rt.cancel_job(client, job).unwrap();
        let work = rt.take_work(job).unwrap();
        rt.complete(work.run()).unwrap();
        assert_eq!(rt.job(client, job).unwrap().state, JobState::Cancelled);
        rt.release_job(client, job).unwrap();
    }
    assert_eq!(rt.task_bytes(), before);
    assert_eq!(
        rt.subscribe(client, version.session).unwrap().cursor,
        version
    );
}

#[test]
#[ignore = "requires a GPU"]
fn playback_export_honors_editor_hiding_without_changing_model_observation() {
    use zipzi_contract::render_export::*;
    let (mut rt, client, version) = fixture(Default::default());
    let draft = rt.begin_draft(client, version).unwrap();
    let (draft, ()) = rt
        .batch(client, draft, |c| {
            let mut state = zipzi_core::document::EditorState::default();
            state.objects.entry(id(3)).or_default().hidden_in_editor = true;
            c.replace_editor_state(state)
        })
        .unwrap();
    let source = QuerySource::Published(rt.publish(client, draft, "Hide quad").unwrap().version);
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("sequence");
    let job = rt
        .request_render_animation(
            client,
            source,
            RenderScene::Playback {
                motions: vec![],
                expressions: vec![],
                inputs: vec![],
                physics: false,
                stabilized_start: false,
            },
            RenderSettings {
                fps: RenderRate { num: 30, den: 1 },
                range: RenderRange::Seconds {
                    start: 0.,
                    end: 0.05,
                },
                framing: RenderFraming::FixedRoi {
                    rect: [0., 0., 1., 1.],
                },
                size: RenderSize::Pixels {
                    width: 16,
                    height: 16,
                },
                textures: Default::default(),
                exact_loop: false,
            },
            RenderOutput::Frames { background: None },
            &destination,
            false,
        )
        .unwrap();
    let work = rt.take_work(job).unwrap();
    rt.complete(work.run()).unwrap();
    rt.job(client, job)
        .unwrap()
        .result
        .as_ref()
        .unwrap()
        .as_ref()
        .unwrap();
    rt.release_job(client, job).unwrap();
    for index in 0..2 {
        let data = std::fs::read(destination.join(format!("frame-{index:06}.png"))).unwrap();
        let png = zipzi_core::image::decode_png(&data).unwrap();
        assert!(png.rgba.chunks_exact(4).all(|pixel| pixel[3] == 0));
    }
    let job = rt
        .request_observation(client, source, params(1), view())
        .unwrap();
    assert_eq!(frames(&finish(&mut rt, client, job))[0].1, [255, 0, 0, 255]);
}
