use std::{fs, path::PathBuf};
use zipzi_project::{ProjectIo, ResourceStore};
use zipzi_rust::{Model, MotionPreview};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat")
}

fn reach() -> Model {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let source = fixture();
    fs::copy(source.join("reach-4.2.json"), root.join("reach.json")).unwrap();
    fs::copy(source.join("dating/dating.atlas"), root.join("reach.atlas")).unwrap();
    fs::copy(source.join("dating/tile.png"), root.join("tile.png")).unwrap();
    Model::import_spine(&root.join("reach.json")).unwrap()
}

#[test]
fn native_roundtrip_and_independent_players() {
    let source = reach();
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("test.zipzi");
    let work = tmp.path().join("assets");
    ProjectIo::new(&work, ResourceStore::default())
        .save(source.document(), source.resources(), &out, None, || true)
        .unwrap();
    let model = Model::open(&out, &work).unwrap();
    assert!(model.diagnostics().is_empty());
    let motion = model.document().skeletal_motion_by_name("reach").unwrap();
    let clip = model.compile_rig(&motion.id).unwrap();
    let mut first = clip.player();
    let mut second = clip.player();
    assert_eq!(clip.events_between(None, 0.5).len(), 1);
    assert!(clip.events_between(Some(0.5), 1.).is_empty());
    let middle = first.advance(0.5).unwrap().positions().to_vec();
    assert_eq!(middle.len(), 4);
    let start = second.advance(0.).unwrap().positions().to_vec();
    assert_ne!(middle, start);
    assert_eq!(first.time(), 0.5);
    assert!(first.advance(99.).unwrap().draws().next().is_none());
    assert_eq!(first.time(), clip.duration());
    assert_eq!(first.advance_looping(0.).unwrap().positions(), start);
    assert_eq!(first.time(), 0.);
    assert_eq!(
        first
            .advance_looping(2. * clip.duration() + 0.5)
            .unwrap()
            .positions(),
        middle
    );
    assert_eq!(first.sample(0.).unwrap().positions(), start);
    assert_eq!(second.sample(0.5).unwrap().positions(), middle);
    for bad in [f32::NAN, f32::INFINITY, -0.1] {
        assert!(second.advance_looping(bad).is_err());
        assert!(second.advance(bad).is_err());
        assert!(second.sample(bad).is_err());
        assert_eq!(second.time(), 0.5);
    }
    assert!(second.sample(2.).is_err());
    assert!(model.compile_rig("missing").is_err());
}

#[cfg(feature = "sdk")]
#[test]
fn sdk_snapshot_shares_resources_and_preserves_the_native_loop_tail() {
    let source = reach();
    let mut motion = source
        .document()
        .skeletal_motion_by_name("reach")
        .unwrap()
        .clone();
    motion.looping = true;
    motion.fps = 30.;
    let id = motion.id.clone();
    let mut draft = source.document().builder();
    draft.replace_motion(motion).unwrap();
    let snapshot =
        zipzi_sdk::Snapshot::new(draft.freeze().unwrap().state, source.resources().clone())
            .unwrap();
    let model = Model::new(snapshot.document().clone(), snapshot.resources().clone());
    assert_eq!(model.document().content_id(), snapshot.content_id());
    assert!(!model.resources().is_empty());
    assert!(model.resources().shares_image_table(snapshot.resources()));
    drop(snapshot);
    drop(source);

    let clip = model.compile_rig(&id).unwrap();
    let mut actor = clip.player();
    let mut clock = MotionPreview::new(model.document());
    clock.set_motion_fades_enabled(false);
    clock.schedule_motion(&id, 0.).unwrap();
    let mut saw_tail = false;
    let mut saw_restart = false;
    for tick in 0..130 {
        let state = clock
            .advance(if tick == 0 { 0. } else { 1. / 60. })
            .unwrap();
        let position = &state.motion_positions[0];
        let frame = actor
            .sample(position.local_time.min(clip.duration()))
            .unwrap();
        let draw = frame.draws().next();
        if position.local_time > clip.duration() {
            // The final attachment key hides the tile until the loop restarts.
            assert!(draw.is_none());
            saw_tail = true;
        }
        if position.loop_index > 0 && position.local_time < 0.1 {
            assert!(draw.is_some());
            saw_restart = true;
        }
        let reference = clock.evaluate_drawables().unwrap();
        if let Some(draw) = draw {
            assert_eq!(draw.positions, reference.drawables[draw.mesh].positions);
        }
    }
    assert!(saw_tail && saw_restart);
    let game = zipzi_rust::RigClip::from_bytes(&clip.to_bytes().unwrap()).unwrap();
    let period = f64::from(game.playback_period());
    assert!(game.looping() && period > 1.);
    let mut actor = game.player();
    for cycle in [0., 1., 15.] {
        let start = cycle * period;
        assert!(actor
            .sample_playback(start + 1.01)
            .unwrap()
            .draws()
            .next()
            .is_none());
        assert!(actor
            .sample_playback(start + period)
            .unwrap()
            .draws()
            .next()
            .is_none());
        assert!(actor
            .sample_playback(start + period + 0.01)
            .unwrap()
            .draws()
            .next()
            .is_some());
    }
}

#[test]
fn live_output_and_recycling_match_reference() {
    let model = Model::import_spine(&fixture().join("dating/timed-tracks.json")).unwrap();
    let id = &model
        .document()
        .skeletal_motion_by_name("shift")
        .unwrap()
        .id;
    assert_eq!(
        model.compile_rig(id).err().unwrap().code,
        "UNSUPPORTED_RIG_CLIP"
    );
    let mut reference = MotionPreview::new(model.document());
    let mut live = model.player();
    reference.schedule_motion(id, 0.).unwrap();
    live.playback_mut().schedule_motion(id, 0.).unwrap();
    for dt in [0., 0.013, 0.1, 0.2, 0.187, 0.125, 0., 0.2, 0.4] {
        reference.advance(dt).unwrap();
        let mut expected = reference.evaluate_drawables().unwrap();
        zipzi_animation::apply_model_opacity(&mut expected, reference.snapshot().model_opacity)
            .unwrap();
        assert_eq!(live.advance(dt).unwrap(), &expected);
    }
    reference.seek(0.25).unwrap();
    assert_eq!(
        live.seek(0.25).unwrap(),
        &reference.evaluate_drawables().unwrap()
    );
}

#[test]
fn raw_samples_match_full_playback_across_boundaries() {
    let sequence = Model::import_spine(&fixture().join("dating/sequence.json")).unwrap();
    for (model, name) in [(reach(), "reach"), (sequence, "seq")] {
        let motion = model.document().skeletal_motion_by_name(name).unwrap();
        let clip = model.compile_rig(&motion.id).unwrap();
        let mut fast = clip.player();
        let mut live = model.player();
        live.playback_mut().schedule_motion(&motion.id, 0.).unwrap();
        live.advance(0.).unwrap();
        let mut previous = 0.;
        for t in [0.001, 0.12, 0.3333, 0.499, 0.5, 0.501, 0.625, 0.83, 0.99] {
            if t >= clip.duration() {
                break;
            }
            let frame = live.advance(t - previous).unwrap();
            let draw = fast.sample(t).unwrap().draws().next().unwrap();
            let expected = &frame.drawables[draw.mesh];
            assert_eq!(draw.texture, expected.texture_slot as usize);
            assert_eq!(draw.uvs, expected.uvs.as_ref());
            assert_eq!(draw.indices, expected.indices.as_ref());
            for (a, b) in draw.positions.iter().zip(&expected.positions) {
                assert!((a.x - b.x).abs().max((a.y - b.y).abs()) < 0.0001);
            }
            previous = t;
        }
    }
}

#[test]
fn state_can_cross_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<Model>();
    shared::<zipzi_rust::RigClip>();
    shared::<zipzi_rust::RigPlayer>();
}

#[test]
fn path_chains_preserve_descendants_and_downstream_local_reads() {
    use zipzi_core::skeleton::RigPoseInput;

    // A chain with an unconstrained tip and an intermediate side branch.
    // The second case forces reconstruction of a local pose after path writes.
    let input = r#"{
        "skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"root"},{"name":"curve","parent":"root"},
            {"name":"a","parent":"root","length":2},
            {"name":"b","parent":"a","x":2,"length":2},
            {"name":"c","parent":"b","x":2,"length":2},
            {"name":"side","parent":"b","y":1},
            {"name":"tip","parent":"c","x":1},
            {"name":"copy","parent":"root"}],
        "slots":[{"name":"guide","bone":"curve","attachment":"line"},
            {"name":"sprite","bone":"tip","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{
            "guide":{"line":{"type":"path","vertexCount":6,"lengths":[12,12],
                "vertices":[-4,0,0,0,4,3,8,-2,12,0,16,0]}},
            "sprite":{"tile":{"width":2,"height":2}}}}],
        "constraints":[{"type":"path","name":"follow","slot":"guide",
            "bones":["a","b","c"],"position":0.1,"rotateMode":"chain","spacingMode":"fixed","spacing":2}EXTRA],
        "animations":{"move":{"bones":{"curve":{"translatey":[{},{"time":1,"value":10}]}}}}
    }"#;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::copy(
        fixture().join("dating/dating.atlas"),
        root.join("rig.atlas"),
    )
    .unwrap();
    fs::copy(fixture().join("dating/tile.png"), root.join("tile.png")).unwrap();
    for extra in [
        "",
        r#",{"type":"transform","name":"copytip","source":"b","bones":["copy"],
        "localSource":true,"localTarget":true,"properties":{"x":{"to":{"x":{}}},"rotate":{"to":{"rotate":{}}}}}"#,
    ] {
        let path = root.join("rig.json");
        fs::write(&path, input.replace("EXTRA", extra)).unwrap();
        let m = Model::import_spine(&path).unwrap();
        let d = m.document();
        let rig = d.prepared_rig().unwrap().unwrap();
        let clip = m.compile_rig(&d.motion_order()[0]).unwrap();
        let clip = zipzi_rust::RigClip::from_bytes(&clip.to_bytes().unwrap()).unwrap();
        let mut player = clip.player();
        let mut locals = rig.bone_tree().setup().to_vec();
        for t in [0.25, 0.75, 0., 0.5, 1.] {
            locals[1].y = t * 10.;
            let expected = rig
                .pose_worlds(RigPoseInput {
                    locals: Some(&locals),
                    ..Default::default()
                })
                .unwrap();
            player.sample(t).unwrap();
            assert_eq!(player.worlds(), expected);
        }
    }
}

#[test]
fn binary_clip_outlives_the_project_and_preserves_events_and_draws() {
    use zipzi_rust::RigClip;
    let (bytes, expected) = {
        let model = reach();
        let motion = model.document().skeletal_motion_by_name("reach").unwrap();
        let clip = model.compile_rig(&motion.id).unwrap();
        let mut player = clip.player();
        let mut expected = Vec::new();
        for frame in 0..=60 {
            let pose = player.sample(frame as f32 / 60.).unwrap();
            expected.push((pose.positions().to_vec(), player.worlds().to_vec()));
        }
        (clip.to_bytes().unwrap(), expected)
    };
    let clip = RigClip::from_bytes(&bytes).unwrap();
    assert_eq!(clip.to_bytes().unwrap(), bytes);
    assert_eq!(clip.events_between(None, 0.5)[0].value, "tap");
    assert!(clip.events_between(Some(0.5), 1.).is_empty());
    let mut actor = clip.player();
    for (frame, (positions, bones)) in expected.iter().enumerate().rev() {
        let sampled = actor.sample(frame as f32 / 60.).unwrap();
        assert_eq!(sampled.positions(), positions);
        for draw in sampled.draws() {
            assert!(draw.texture < clip.texture_ids().len());
            assert!(draw.mesh < clip.mesh_ids().len());
            assert_eq!(draw.uvs.len(), draw.positions.len());
        }
        assert_eq!(actor.worlds(), bones);
    }
}
