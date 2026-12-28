use std::{fs, path::PathBuf};
use zipzi_project::{ProjectIo, ResourceStore};
use zipzi_rust::{GameModel, Model, MotionPreview};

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
fn baked_reach_matches_standalone_fixture() {
    let weighted = playback_fixture("weighted")
        .bake(&Default::default())
        .unwrap();
    assert_eq!(
        weighted.bytes.as_slice(),
        include_bytes!("data/weighted.zzr")
    );
    let package = reach().bake(&Default::default()).unwrap();
    assert_eq!(package.bytes.as_slice(), include_bytes!("data/reach.zzr"));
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
    let compiled = model.compile(&Default::default()).unwrap();
    let h = compiled.motion(&motion.id).unwrap();
    let clip = compiled.plan(h).unwrap();
    let mut first = compiled.instance();
    first.select(h).unwrap();
    let mut second = first.fork().unwrap();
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
        assert!(second.advance(bad.into()).is_err());
        assert!(second.sample(bad).is_err());
        assert_eq!(second.time(), 0.5);
    }
    assert!(second.sample(2.).is_err());
    assert!(compiled.motion("missing").is_err());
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
    let model = Model::from_snapshot(&snapshot);
    assert_eq!(model.document().content_id(), snapshot.content_id());
    assert!(!model.resources().is_empty());
    assert!(model.resources().shares_image_table(snapshot.resources()));
    let compiled = snapshot.compile_playback().unwrap();
    let h = compiled.motion(&id).unwrap();
    assert!(snapshot.clone().compile_playback().unwrap().plan(h).is_ok());
    drop(snapshot);
    drop(source);

    let h = compiled.motion(&id).unwrap();
    let clip = compiled.plan(h).unwrap();
    let mut actor = compiled.instance();
    actor.select(h).unwrap();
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
    let package = model.bake(&Default::default()).unwrap();
    let loaded = GameModel::from_bytes(&package.bytes).unwrap().model;
    let h = loaded.motion(&id).unwrap();
    let game = loaded.plan(h).unwrap();
    let period = f64::from(game.playback_period());
    assert!(game.looping() && period > 1.);
    let mut actor = loaded.instance();
    actor.select(h).unwrap();
    for tick in [62, 124, 186] {
        assert_eq!(
            actor
                .sample_playback(tick as f64 / 60.)
                .unwrap()
                .draws()
                .len(),
            0
        );
        assert_eq!(
            actor
                .sample_playback((tick + 1) as f64 / 60.)
                .unwrap()
                .draws()
                .len(),
            1
        );
    }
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
#[cfg(feature = "sdk")]
fn physics_timeline_restores_skin_layers_and_pending_delivery_after_cancellation() {
    use zipzi_core::skeleton::BoneChannel;
    use zipzi_rust::{Activation, Timeline};
    let root = fixture().join("dating");
    let tmp = tempfile::tempdir().unwrap();
    for file in ["tile.png", "timed-tracks.atlas"] {
        fs::copy(root.join(file), tmp.path().join(file)).unwrap();
    }
    let mut data: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("timed-tracks.json")).unwrap()).unwrap();
    data["events"] = serde_json::json!({"tap":{}});
    data["animations"]["shift"]["events"] = serde_json::json!([{"time":0.5,"name":"tap"}]);
    data["skins"].as_array_mut().unwrap().push(serde_json::json!({"name":"alt","attachments":{"sprite":{"tile":{"path":"tile0","width":4,"height":2}}}}));
    let path = tmp.path().join("timed-tracks.json");
    fs::write(&path, data.to_string()).unwrap();
    let src = Model::import_spine(&path).unwrap();
    let snap = zipzi_sdk::Snapshot::new(src.document().clone(), src.resources().clone()).unwrap();
    let loaded = GameModel::from_bytes(&src.bake(&Default::default()).unwrap().bytes)
        .unwrap()
        .model;
    let tick = |n: u32| f64::from(n) / 60.;
    for model in [snap.compile_playback().unwrap(), loaded] {
        let mut t = model.timeline();
        let h = model.motion_by_name("shift").unwrap();
        let alt = model.skins().find(|(_, s)| s.name == "alt").unwrap().0;
        let root = &model.bones()[0].id;
        let mut a = Activation::immediate(h);
        let first = t.schedule(0., a).unwrap();
        a.lane = 1;
        a.weight = 0.5;
        let second = t.schedule(tick(16), a).unwrap();
        t.set_bone(tick(20), root, BoneChannel::X, Some(7.))
            .unwrap();
        t.set_bone(tick(24), root, BoneChannel::X, None).unwrap();
        t.set_skins(tick(31), Some(&[alt])).unwrap();
        t.set_skins(tick(40), None).unwrap();
        t.stop(tick(46), 1).unwrap();
        let mut cold = t.fork().unwrap();
        let mut stepped = t.fork().unwrap();
        let compare = |x: &Timeline, y: &Timeline| {
            assert_eq!(x.worlds(), y.worlds());
            assert_eq!(x.frame().positions(), y.frame().positions());
            assert_eq!(
                x.frame().draws().map(|d| d.id).collect::<Vec<_>>(),
                y.frame().draws().map(|d| d.id).collect::<Vec<_>>()
            );
            let layers = |t: &Timeline| {
                t.layers()
                    .iter()
                    .map(|l| (l.time, l.weight))
                    .collect::<Vec<_>>()
            };
            assert_eq!(layers(x), layers(y));
            assert_eq!(
                x.frame_events().map(|e| e.activation).collect::<Vec<_>>(),
                y.frame_events().map(|e| e.activation).collect::<Vec<_>>()
            );
        };
        t.advance_to(tick(23) + 0.003).unwrap();
        let checkpoint = t.snapshot();
        let saved = t.fork().unwrap();
        assert!(t.advance_to_with_progress(tick(48), |n, _| n < 36).is_err());
        compare(&t, &saved);
        assert_eq!(t.time(), saved.time());
        let mut seen = vec![];
        for n in 1..=50 {
            stepped.advance_to(tick(n)).unwrap();
            seen.extend(stepped.events().map(|e| (n, e.activation)));
            if n == 20 {
                assert_eq!(stepped.worlds()[0].origin[0], 7.);
            }
            if n == 47 {
                assert_eq!(stepped.layers().len(), 1);
            }
            if [24, 30, 31, 39, 40, 46, 47, 50].contains(&n) {
                cold.seek(tick(n)).unwrap();
                assert_eq!(cold.events().count(), 0);
                compare(&stepped, &cold);
            }
        }
        assert_eq!(seen, [(31, first), (46, second)]);
        for _ in 0..2 {
            t.advance_to(tick(50)).unwrap();
            assert_eq!(
                t.events().map(|e| e.activation).collect::<Vec<_>>(),
                [first, second]
            );
            compare(&t, &stepped);
            t.restore(&checkpoint).unwrap();
            compare(&t, &saved);
            assert_eq!(t.events().count(), 0);
        }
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
    let package = model.bake(&Default::default()).unwrap();
    let compiled = GameModel::from_bytes(&package.bytes).unwrap().model;
    let mut player = compiled.instance();
    player
        .select(compiled.motion_by_name("shift").unwrap())
        .unwrap();
    let mut replay = player.fork().unwrap();
    for tick in 0..=60 {
        let t = tick as f64 / 60.;
        player.advance_to(t).unwrap();
        replay.seek(t).unwrap();
        assert_eq!(player.worlds(), replay.worlds());
        player.advance_to(t + 0.001).unwrap();
    }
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
fn animated_alpha_reveals_setup_hidden_sequences_and_keeps_visible_ranges() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fixture().join("dating");
    for file in ["tile.png", "sequence.atlas"] {
        fs::copy(root.join(file), tmp.path().join(file)).unwrap();
    }
    let mut data: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("sequence.json")).unwrap()).unwrap();
    data["slots"][0]["color"] = "ffffff00".into();
    data["slots"][1]["attachment"] = "tile0".into();
    data["skins"][0]["attachments"]["empty"] = serde_json::json!({"tile0":{"width":2,"height":2}});
    data["animations"]["seq"]["slots"] = serde_json::json!({"sprite":{"rgba":[
        {"color":"ffffff00"},{"time":0.5,"color":"ffffffff"},{"time":1,"color":"ffffff00"}
    ]}});
    let path = tmp.path().join("sequence.json");
    fs::write(&path, data.to_string()).unwrap();
    let model = Model::import_spine(&path).unwrap();
    let doc = model.document();
    let mut editing = zipzi_animation::MotionEditingPreview::new(doc);
    let id = &doc.skeletal_motion_by_name("seq").unwrap().id;
    let game = GameModel::from_bytes(&model.bake(&Default::default()).unwrap().bytes).unwrap();
    let mut actor = game.model.instance();
    actor
        .select(game.model.motion_by_name("seq").unwrap())
        .unwrap();
    for t in [0., 0.5, 1., 0.25, 0.625, 0.] {
        editing.sample(Some(id), t).unwrap();
        let full = editing.evaluate_drawables().unwrap();
        let frame = actor.sample(t).unwrap();
        let count = if t == 0. || t == 1. { 1 } else { 2 };
        assert_eq!(frame.draws().len(), count, "time {t}");
        assert_eq!(frame.positions().len(), count * 4);
        for draw in frame.draws() {
            let expected = &full.drawables[draw.mesh];
            assert_eq!(draw.uvs, expected.uvs.as_ref());
            assert_eq!(draw.positions, expected.positions.as_slice());
            assert_eq!(draw.appearance.opacity, expected.opacity);
        }
    }
}

#[test]
fn raw_samples_match_full_playback_across_boundaries() {
    let sequence = Model::import_spine(&fixture().join("dating/sequence.json")).unwrap();
    for (model, name) in [(reach(), "reach"), (sequence, "seq")] {
        let motion = model.document().skeletal_motion_by_name(name).unwrap();
        let compiled = zipzi_animation::playback::model_input(model.document())
            .unwrap()
            .prepare()
            .unwrap();
        let h = compiled.motion(&motion.id).unwrap();
        let clip = compiled.plan(h).unwrap();
        let mut fast = compiled.instance();
        fast.select(h).unwrap();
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
    shared::<zipzi_rust::CompiledModel>();
    shared::<zipzi_rust::Instance>();
}

fn path_chain(extra: &str, weighted: bool) -> Model {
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
            "sprite":{"tile":ATTACHMENT}}}],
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
    let attachment = if weighted {
        r#"{"type":"mesh","path":"tile","uvs":[0,0,1,0,0,1],"triangles":[0,1,2],
            "vertices":[1,2,0,0,1,1,2,1,0,1,1,2,0,1,1]}"#
    } else {
        r#"{"width":2,"height":2}"#
    };
    let path = root.join("rig.json");
    fs::write(
        &path,
        input
            .replace("EXTRA", extra)
            .replace("ATTACHMENT", attachment),
    )
    .unwrap();
    Model::import_spine(&path).unwrap()
}

#[test]
fn path_chains_preserve_descendants_and_downstream_local_reads() {
    use zipzi_core::skeleton::RigPoseInput;

    // A chain with an unconstrained tip and an intermediate side branch.
    // The second case forces reconstruction of a local pose after path writes.
    for extra in [
        "",
        r#",{"type":"transform","name":"copytip","source":"b","bones":["copy"],
        "localSource":true,"localTarget":true,"properties":{"x":{"to":{"x":{}}},"rotate":{"to":{"rotate":{}}}}}"#,
    ] {
        let m = path_chain(extra, false);
        let d = m.document();
        let rig = d.prepared_rig().unwrap().unwrap();
        let compiled = GameModel::from_bytes(&m.bake(&Default::default()).unwrap().bytes)
            .unwrap()
            .model;
        let mut player = compiled.instance();
        player
            .select(compiled.motion_by_name("move").unwrap())
            .unwrap();
        let mut locals = rig.bone_tree().setup().to_vec();
        for t in [0.25, 0.75, 0., 0.5, 1.] {
            locals[1].y = f64::from(t) * 10.;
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
    let (bytes, expected) = {
        let model = reach();
        let motion = model.document().skeletal_motion_by_name("reach").unwrap();
        let compiled = model.compile(&Default::default()).unwrap();
        let mut player = compiled.instance();
        player
            .select(compiled.motion_by_name(&motion.name).unwrap())
            .unwrap();
        let mut expected = Vec::new();
        for frame in 0..=60 {
            let pose = player.sample(frame as f32 / 60.).unwrap();
            expected.push((pose.positions().to_vec(), player.worlds().to_vec()));
        }
        (model.bake(&Default::default()).unwrap().bytes, expected)
    };
    let compiled = GameModel::from_bytes(&bytes).unwrap().model;
    let h = compiled.motion_by_name("reach").unwrap();
    let clip = compiled.plan(h).unwrap();
    assert_eq!(clip.events_between(None, 0.5)[0].value, "tap");
    assert!(clip.events_between(Some(0.5), 1.).is_empty());
    let mut actor = compiled.instance();
    actor.select(h).unwrap();
    for (frame, (positions, bones)) in expected.iter().enumerate().rev() {
        let sampled = actor.sample(frame as f32 / 60.).unwrap();
        assert_eq!(sampled.positions(), positions);
        for draw in sampled.draws() {
            assert!(draw.texture < compiled.texture_ids().len());
            assert!(draw.mesh < compiled.mesh_ids().len());
            assert_eq!(draw.uvs.len(), draw.positions.len());
        }
        assert_eq!(actor.worlds(), bones);
    }
}

fn playback_fixture(name: &str) -> Model {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(format!("{name}.json"));
    fs::copy(
        fixture().join("../playback").join(format!("{name}.json")),
        &path,
    )
    .unwrap();
    fs::copy(
        fixture().join("dating/dating.atlas"),
        path.with_extension("atlas"),
    )
    .unwrap();
    fs::copy(
        fixture().join("dating/tile.png"),
        tmp.path().join("tile.png"),
    )
    .unwrap();
    Model::import_spine(&path).unwrap()
}

#[test]
fn model_roundtrip_swaps_weighted_motion_and_retains_independent_instances() {
    let model = playback_fixture("weighted");
    let package = model.bake(&Default::default()).unwrap();
    let other = playback_fixture("weighted")
        .bake(&Default::default())
        .unwrap();
    assert_eq!(package.bytes, other.bytes);
    assert_eq!(package.payloads, other.payloads);
    assert_eq!(package.payloads.len(), 1);
    let loaded = GameModel::from_bytes(&package.bytes).unwrap().model;
    let compiled = model.compile(&Default::default()).unwrap();
    let mut a = compiled.instance();
    let mut b = loaded.instance();
    let mut preview = zipzi_animation::MotionEditingPreview::new(model.document());
    for name in ["idle", "motion", "idle"] {
        let id = &model.document().skeletal_motion_by_name(name).unwrap().id;
        let handle = compiled.motion_by_name(name).unwrap();
        let foreign = loaded.motion(compiled.plan(handle).unwrap().id()).unwrap();
        a.select(handle).unwrap();
        b.select(foreign).unwrap();
        assert!(b.select(handle).is_err());
        for i in (0..=60).chain((0..60).rev()) {
            let t = i as f32 / 60.;
            let frame = a.sample(t).unwrap();
            let replay = b.sample(t).unwrap();
            preview.sample(Some(id), t).unwrap();
            let expected = preview.evaluate_drawables().unwrap();
            assert_eq!(frame.positions(), replay.positions());
            assert_eq!(frame.positions(), expected.drawables[0].positions);
            assert_eq!(a.worlds(), b.worlds());
        }
    }
    assert!(b.restore(&a.snapshot()).is_err());
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("package");
    package.publish(&dir).unwrap();
    assert!(package.publish(&dir).is_err());
    let (_, images) = GameModel::load(&dir).unwrap();
    fs::write(dir.join("0.png"), b"corrupt").unwrap();
    assert!(GameModel::load(&dir).is_err());
    assert_eq!(images[0].as_ref(), package.payloads[0]);
    assert_eq!(b.sample(0.).unwrap().draws().len(), 1);
}

#[test]
fn attachment_override_wins_over_hide_and_rejects_foreign_placeholders_atomically() {
    let source = reach();
    let model = source.compile(&Default::default()).unwrap();
    let hand = &model.slots()[0];
    let tile = hand.setup_placeholder_id.as_deref();
    assert!(tile.is_some());
    let mut actor = model.instance();
    actor
        .select(model.motion_by_name("reach").unwrap())
        .unwrap();
    assert_eq!(actor.sample(1.).unwrap().draws().len(), 0);
    actor.set_attachment(&hand.id, tile).unwrap();
    assert_eq!(actor.sample(1.).unwrap().draws().len(), 1);
    assert!(actor.set_attachment(&hand.id, Some("missing")).is_err());
    assert_eq!(actor.sample(1.).unwrap().draws().len(), 1);
    actor.set_attachment(&hand.id, None).unwrap();
    assert_eq!(actor.sample(0.).unwrap().draws().len(), 0);
    actor.clear_overrides();
    assert_eq!(actor.sample(0.).unwrap().draws().len(), 1);
    assert_eq!(actor.sample(1.).unwrap().draws().len(), 0);
}

#[test]
fn empty_skin_and_attachment_overrides_are_local() {
    let source = playback_fixture("empty-skin");
    let model = GameModel::from_bytes(&source.bake(&Default::default()).unwrap().bytes)
        .unwrap()
        .model;
    let mut a = model.instance();
    let mut b = model.instance();
    assert_eq!(a.sample(0.).unwrap().draws().len(), 0);
    let skin = model.skins().find(|(_, s)| s.name == "visible").unwrap().0;
    a.set_skins(&[skin]).unwrap();
    assert_eq!(a.sample(0.).unwrap().draws().len(), 1);
    assert_eq!(b.sample(0.).unwrap().draws().len(), 0);
    let snapshot = a.snapshot();
    a.set_attachment(&model.slots()[0].id, None).unwrap();
    assert_eq!(a.sample(0.).unwrap().draws().len(), 0);
    b.restore(&snapshot).unwrap();
    assert_eq!(b.frame().draws().len(), 1);
    a.clear_overrides();
    assert_eq!(a.sample(0.).unwrap().draws().len(), 1);
    a.set_skins(&[]).unwrap();
    assert_eq!(a.sample(0.).unwrap().draws().len(), 0);
}

#[test]
fn loop_events_replay_without_redelivery() {
    let source = playback_fixture("weighted");
    let mut input = zipzi_animation::playback::model_input(source.document()).unwrap();
    let m = input
        .motions
        .iter_mut()
        .find(|m| m.name == "motion")
        .unwrap();
    m.looping = true;
    m.fps = 30.;
    let compiled = input.prepare().unwrap();
    let mut player = compiled.instance();
    player
        .select(compiled.motion_by_name("motion").unwrap())
        .unwrap();
    player.advance_to(0.).unwrap();
    assert_eq!(player.events().count(), 1);
    player.advance_to(0.).unwrap();
    assert_eq!(player.events().count(), 0);
    player.advance_to(124. / 60.).unwrap();
    assert_eq!(
        player
            .events()
            .map(|(i, e)| (i, e.skeletal.as_ref().unwrap().int))
            .collect::<Vec<_>>(),
        [(0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]
    );
    let state = player.snapshot();
    player.advance_to(125. / 60.).unwrap();
    assert_eq!(player.events().count(), 1);
    player.restore(&state).unwrap();
    assert_eq!(player.events().count(), 0);
    let old = player.frame().positions().to_vec();
    assert!(player.advance_to(1e8).is_err());
    assert_eq!(player.frame().positions(), old);
    player.advance_to(125. / 60.).unwrap();
    assert_eq!(player.events().count(), 1);
    player.seek(0.5).unwrap();
    assert_eq!(player.events().count(), 0);
}

#[test]
fn scalar_parameters_expression_release_and_nested_opacity() {
    use zipzi_contract::{
        document::*,
        function::PropertyKey,
        model::{Parameter, Part},
    };
    let source = playback_fixture("weighted");
    let mut input = zipzi_animation::playback::model_input(source.document()).unwrap();
    input.controls.parameters.push(Parameter {
        id: "x".into(),
        minimum: 0.,
        maximum: 1.,
        default_value: 0.,
        ..Default::default()
    });
    input.controls.parts = vec![
        Part {
            id: "outer".into(),
            enabled: true,
            ..Default::default()
        },
        Part {
            id: "inner".into(),
            parent_id: "outer".into(),
            enabled: true,
            ..Default::default()
        },
    ];
    input.meshes[0].mesh.part_id = "inner".into();
    input.controls.expressions.push(ExpressionAsset {
        id: "smile".into(),
        name: "smile".into(),
        file_type: None,
        fade_in: None,
        fade_out: None,
        entries: vec![ExpressionEntry {
            id: "add".into(),
            target: ExpressionTarget::Resolved {
                parameter_id: "x".into(),
            },
            value: 0.25,
            blend: None,
            extensions: Default::default(),
        }],
        extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
    });
    let track = |id: &str, key: PropertyKey, from: f32, to: f32| MotionTrack {
        before_first: zipzi_contract::function::BeforeFirst::Evaluate,
        id: id.into(),
        target: MotionTrackTarget::Property { key },
        initial: MotionKey {
            id: format!("{id}/0"),
            time: 0.,
            value: from,
        },
        segments: std::sync::Arc::new(vec![MotionSegment::new(
            MotionKey {
                id: format!("{id}/1"),
                time: 1.,
                value: to,
            },
            MotionCurve::Linear {},
        )]),
        fade_in: None,
        fade_out: None,
        extensions: Default::default(),
    };
    input.motions[0].scalar_tracks = vec![
        track(
            "x",
            PropertyKey::Parameter {
                parameter: "x".into(),
            },
            0.,
            1.,
        ),
        track(
            "outer",
            PropertyKey::PartOpacity {
                part: "outer".into(),
            },
            0.5,
            0.5,
        ),
        track(
            "inner",
            PropertyKey::PartOpacity {
                part: "inner".into(),
            },
            0.5,
            0.5,
        ),
        track("opacity", PropertyKey::ModelOpacity, 0.5, 0.5),
    ];
    let model = input.prepare().unwrap();
    let mut actor = model.instance();
    let motion = model.motions().next().unwrap().0;
    actor.select(motion).unwrap();
    assert_eq!(
        model
            .motion_issues(motion)
            .unwrap()
            .map(|issue| (issue.code, issue.object_id))
            .collect::<Vec<_>>(),
        ["outer", "inner"].map(|id| (
            zipzi_rust::AnimationIssueCode::PartOpacityWithoutPose,
            id.to_string()
        ))
    );
    actor.set_expression("smile", Some(1.)).unwrap();
    let draw = actor.sample(0.5).unwrap().draws().next().unwrap();
    // Without Pose the two part tracks write control channels only.
    assert_eq!(draw.appearance.opacity, 0.5);
    assert_eq!(actor.parameter("x"), Some(0.75));
    actor.set_parameter("x", Some(0.9)).unwrap();
    actor.sample(0.5).unwrap();
    assert_eq!(actor.parameter("x"), Some(1.));
    let fork = actor.fork().unwrap();
    actor.set_parameter("x", None).unwrap();
    actor.set_expression("smile", None).unwrap();
    actor.sample(0.5).unwrap();
    assert_eq!(actor.parameter("x"), Some(0.5));
    assert_eq!(fork.parameter("x"), Some(1.));
    let mut clock = model.timeline();
    clock
        .schedule(
            0.,
            zipzi_rust::Activation::immediate(model.motions().next().unwrap().0),
        )
        .unwrap();
    clock.set_parameter(0.2, "x", Some(0.3)).unwrap();
    clock.set_expression(0.2, "smile", Some(1.)).unwrap();
    clock.set_parameter(0.4, "x", None).unwrap();
    clock.set_expression(0.4, "smile", None).unwrap();
    clock.advance_to(0.33).unwrap();
    assert_eq!(clock.parameter("x"), Some(0.55));
    let mut copy = clock.fork().unwrap();
    clock.seek(0.5).unwrap();
    copy.advance_to(0.5).unwrap();
    assert_eq!(clock.parameter("x"), copy.parameter("x"));
    assert_eq!(copy.parameter("x"), Some(29. / 60.));
    assert!(clock.set_parameter(0.4, "x", Some(0.)).is_err());
    clock.seek(0.3).unwrap();
    assert_eq!(clock.parameter("x"), Some(0.55));
}

#[test]
fn ordered_sliders_drive_the_next_solver_without_starting_another_player() {
    let tmp = tempfile::tempdir().unwrap();
    let path = fixture()
        .join("../function/playback/slider-v53.zipzi")
        .canonicalize()
        .unwrap();
    let source = Model::open(&path, tmp.path()).unwrap();
    let game = GameModel::from_bytes(&source.bake(&Default::default()).unwrap().bytes).unwrap();
    let lid = game
        .model
        .bones()
        .iter()
        .position(|b| b.name == "lid")
        .unwrap();
    let mut actor = game.model.instance();
    actor.sample(0.).unwrap();
    assert_eq!(actor.worlds()[lid].origin[0], 15.);
    assert_eq!(actor.events().count(), 0);
}

#[test]
fn zero_one_and_many_motions_share_a_single_rig_and_reject_ambiguous_names() {
    let source = playback_fixture("weighted");
    let mut input = zipzi_animation::playback::model_input(source.document()).unwrap();
    let idle = input.motions[0].clone();
    input.registrations.clear();
    for count in [0, 1, 2, 100] {
        input.motions = (0..count)
            .map(|n| {
                let mut m = idle.clone();
                m.id = n.to_string();
                m
            })
            .collect();
        let model = input.clone().prepare().unwrap();
        assert_eq!(model.motions().len(), count);
        assert_eq!(model.motion_by_name(&idle.name).is_ok(), count == 1);
        assert_eq!(model.instance().sample(0.).unwrap().draws().len(), 1);
        assert_eq!(model.bones().len(), 2);
    }
}

#[test]
fn mixed_programs_share_controls_physics_and_geometry_with_preview() {
    for name in [
        "playback/hair",
        "playback/strands",
        "playback/joy",
        "properties/turn",
        "scalar/slider",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let path = fixture()
            .join(format!("../function/{name}-v53.zipzi"))
            .canonicalize()
            .unwrap();
        let source = Model::open(&path, tmp.path()).unwrap();
        let doc = source.document();
        let direct = source.compile(&Default::default()).unwrap();
        let package = source.bake(&Default::default()).unwrap();
        let game = GameModel::from_bytes(&package.bytes).unwrap();
        for id in doc.motion_order() {
            let mut preview = MotionPreview::new(doc);
            preview.set_physics_enabled(true);
            preview.set_motion_fades_enabled(false);
            preview.schedule_motion(id, 0.).unwrap();
            let mut clocks = [&direct, &game.model].map(|p| {
                let mut c = p.timeline();
                c.schedule(0., zipzi_rust::Activation::immediate(p.motion(id).unwrap()))
                    .unwrap();
                c
            });
            for t in [0.0, 0.101, 0.25, 0.5, 1., 1.599, 0.5] {
                preview.seek(t as f32).unwrap();
                let frame = preview.evaluate_drawables().unwrap();
                for clock in &mut clocks {
                    clock.seek(t).unwrap();
                    for param in doc.parameter_order() {
                        let a = clock.parameter(param).unwrap();
                        let b = preview.snapshot().parameters[param];
                        assert!((a - b).abs() < 0.0001, "{name} {id} {t} {param} {a} != {b}");
                    }
                    let mut expected = frame
                        .drawables
                        .iter()
                        .filter(|d| d.enabled && d.visible && d.renderable && d.opacity > 0.)
                        .collect::<Vec<_>>();
                    expected.sort_by_key(|d| d.render_order);
                    assert_eq!(clock.frame().draws().len(), expected.len());
                    for (a, b) in clock.frame().draws().zip(expected) {
                        assert_eq!(a.positions.len(), b.positions.len());
                        assert!(
                            a.positions
                                .iter()
                                .zip(&b.positions)
                                .all(
                                    |(p, q)| (p.x - q.x).abs() < 0.001 && (p.y - q.y).abs() < 0.001
                                ),
                            "{name} {id} {t} {}",
                            a.mesh
                        );
                    }
                    assert_eq!(clock.events().count(), 0);
                }
            }
            let mut other = clocks[0].fork().unwrap();
            let original = other.frame().retain();
            for t in [0.551, 0.6, 0.75, 0.893, 0.997] {
                other.advance_hidden_to(t).unwrap();
                assert!(!other.has_current_frame());
                assert_eq!(other.frame().positions(), original.view().positions());
            }
            let restored = other.fork().unwrap();
            other.advance_to(0.997).unwrap();
            assert!(other.has_current_frame());
            assert_eq!(other.frame().positions(), restored.frame().positions());
            assert_eq!(other.events().count(), 0);
            clocks[0].advance_to(0.997).unwrap();
            assert_eq!(other.frame().positions(), clocks[0].frame().positions());
        }
    }
}

#[test]
fn edited_motion_reuses_only_compatible_blocks_and_matches_cold_prepare() {
    let source = playback_fixture("weighted");
    let mut input = zipzi_animation::playback::model_input(source.document()).unwrap();
    let first = input.clone().prepare().unwrap();
    let weak = first.downgrade();
    let idle = input.motions.iter().position(|m| m.name == "idle").unwrap();
    let changed = 1 - idle;
    input.motions[changed].looping = !input.motions[changed].looping;
    let edited = input
        .clone()
        .prepare_reusing(weak.upgrade().as_ref())
        .unwrap();
    let cold = input.clone().prepare().unwrap();
    assert!(first.shares_topology(&edited));
    assert!(first.shares_geometry(&edited));
    assert!(first.shares_motion(&edited, &input.motions[idle].id));
    assert!(!first.shares_motion(&edited, &input.motions[changed].id));
    let mut a = edited.instance();
    let mut b = cold.instance();
    for m in &input.motions {
        assert!(a.select(first.motion(&m.id).unwrap()).is_err());
        a.select(edited.motion(&m.id).unwrap()).unwrap();
        b.select(cold.motion(&m.id).unwrap()).unwrap();
        for i in 0..=125 {
            let t = i as f64 / 60.;
            assert_eq!(
                a.advance_to(t).unwrap().positions(),
                b.advance_to(t).unwrap().positions()
            );
            assert_eq!(a.worlds(), b.worlds());
        }
    }
    input.meshes[0].mesh.base_positions[0].x += 1.;
    let geometry_edit = input.clone().prepare_reusing(Some(&edited)).unwrap();
    assert!(edited.shares_topology(&geometry_edit));
    assert!(!edited.shares_geometry(&geometry_edit));
    let idle_id = input.motions[idle].id.clone();
    input.rig.bones[0].length += 1.;
    let rig_edit = input.prepare_reusing(Some(&geometry_edit)).unwrap();
    assert!(!rig_edit.shares_topology(&geometry_edit));
    assert!(!rig_edit.shares_motion(&geometry_edit, &idle_id));
    drop(first);
    assert!(weak.upgrade().is_none());
}

#[test]
fn glue_uses_authored_vertices_before_clipping_and_the_empty_end_slot_ends_the_clip() {
    use zipzi_core::types::{Glue, GlueVertexPair};
    let source = playback_fixture("clipped");
    let mut input = zipzi_animation::playback::model_input(source.document()).unwrap();
    assert_eq!(input.meshes.len(), 2);
    let first = input
        .meshes
        .iter()
        .position(|g| g.mesh.base_positions[0].x < 2.)
        .unwrap();
    let (a, b) = (&input.meshes[first].mesh, &input.meshes[1 - first].mesh);
    assert_eq!(
        input.controls.parts.len(),
        source.document().part_order().len()
    );
    input.controls.glue.push(Glue {
        id: "seam".into(),
        mesh_a_id: a.id.clone().into(),
        mesh_b_id: b.id.clone().into(),
        pairs: a
            .vertex_ids
            .iter()
            .zip(&b.vertex_ids)
            .enumerate()
            .map(|(i, (&a, &b))| GlueVertexPair {
                id: i.to_string(),
                vertex_a: Some(a),
                vertex_b: Some(b),
                weight_a: 0.,
                weight_b: 0.25,
            })
            .collect(),
        ..Default::default()
    });
    let binding = source.document().prepared_rig().unwrap().unwrap().binding();
    let original = input
        .clone()
        .prepare_with_bindings(None, Some(binding), None)
        .unwrap();
    assert!(binding.shares_topology(&original));
    input.meshes.swap(0, 1);
    let model = input
        .prepare_with_bindings(Some(&original), Some(binding), None)
        .unwrap();
    assert!(!binding.shares_topology(&model));
    assert!(!original.shares_topology(&model));
    let mut prior = original.instance();
    prior
        .select(original.motion_by_name("still").unwrap())
        .unwrap();
    let mut actor = model.instance();
    actor
        .select(model.motion_by_name("still").unwrap())
        .unwrap();
    let view = actor.sample(0.).unwrap();
    let old = prior.sample(0.).unwrap();
    assert_eq!(old.positions(), view.positions());
    assert!(old.draws().map(|d| d.id).eq(view.draws().map(|d| d.id)));
    let mut draws = view.draws();
    let clipped = draws.next().unwrap();
    assert!(!clipped.indices.is_empty());
    assert!(clipped.positions.iter().all(|p| p.x <= 1e-6));
    let whole = draws.next().unwrap();
    assert_eq!(whole.positions.len(), 4);
    assert!(whole.positions.iter().all(|p| p.x >= 2. && p.x <= 4.));
    assert!(whole.positions.iter().any(|p| p.x == 2.));
}

#[test]
fn filtered_and_observed_sampling_does_not_modify_shared_tracks() {
    use zipzi_contract::kernel_tasks::{ClipSelection, ClipSelectionItem, ClipSelectionMode};
    let source = playback_fixture("weighted");
    let doc = source.document();
    let clip = doc.skeletal_motion_by_name("idle").unwrap();
    let tracks = &clip.skeletal.as_ref().unwrap().channels.scalars;
    let selection = ClipSelection {
        mode: ClipSelectionMode::Exclude,
        items: tracks
            .iter()
            .map(|t| ClipSelectionItem::Track {
                track: t.id.clone(),
            })
            .collect(),
    };
    let filter = zipzi_animation::ClipFilter::new(doc, &clip.id, &selection).unwrap();
    let mut preview = zipzi_animation::MotionEditingPreview::new(doc);
    preview.sample(Some(&clip.id), 0.).unwrap();
    let setup = preview.evaluate_drawables().unwrap().drawables[0]
        .positions
        .to_vec();
    preview.sample(Some(&clip.id), 0.5).unwrap();
    let full = preview.evaluate_drawables().unwrap().drawables[0]
        .positions
        .to_vec();
    assert_ne!(full, setup);
    let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
    let observed = preview.evaluate_observation(Some(&mut pose), None).unwrap();
    assert_eq!(observed.drawables[0].positions.as_slice(), full);
    preview.set_clip_filter(Some(std::sync::Arc::new(filter)));
    preview.sample(Some(&clip.id), 0.5).unwrap();
    assert_eq!(
        preview.evaluate_drawables().unwrap().drawables[0]
            .positions
            .as_slice(),
        setup
    );
    preview.set_clip_filter(None);
    preview.sample(Some(&clip.id), 0.5).unwrap();
    assert_eq!(
        preview.evaluate_drawables().unwrap().drawables[0]
            .positions
            .as_slice(),
        full
    );
}

#[test]
fn scalar_binding_replaces_edited_keys_but_keeps_old_readers() {
    use zipzi_eval::model::ScalarPlan;
    let source = playback_fixture("weighted");
    let doc = source.document();
    let rig = doc.prepared_rig().unwrap().unwrap().binding();
    let clip = doc.skeletal_motion_by_name("idle").unwrap();
    let mut channels = clip.skeletal.as_ref().unwrap().channels.clone();
    let compile =
        |c: &std::sync::Arc<_>| ScalarPlan::for_clip(Some(rig), &clip.id, c, clip.fps).unwrap();
    let count = ScalarPlan::build_count();
    let old = compile(&channels);
    let _ = compile(&channels);
    assert_eq!(ScalarPlan::build_count() - count, 1);
    let tracks = &mut std::sync::Arc::make_mut(&mut channels).scalars;
    let key = &mut tracks[0].curve.initial;
    key.time = 0.25;
    key.value = 0.;
    let edited = compile(&channels);
    assert_eq!(ScalarPlan::build_count() - count, 2);
    assert!(edited.samples(0., false, |_| true).all(|(n, ..)| n != 0));
    assert!(old.samples(0., false, |_| true).any(|(n, ..)| n == 0));
    assert!(edited
        .samples(0.25, false, |_| true)
        .any(|(n, _, _, v)| n == 0 && v == 0.));
    assert!(edited
        .samples(0.25, false, |n| n != 0)
        .all(|(n, ..)| n != 0));
}

#[test]
fn native_deform_binding_follows_vertex_and_influence_order_without_rebuilding_static_geometry() {
    use std::sync::Arc;
    use zipzi_contract::{
        model::Vec2,
        skeleton::{DeformKey, MeshInfluenceOffset},
    };
    let source = playback_fixture("weighted");
    let doc = source.document();
    let mut input = zipzi_animation::playback::model_input(doc).unwrap();
    let original = zipzi_animation::playback::prepare_model(doc, input.clone(), None).unwrap();
    let mesh = &input.meshes[0].mesh;
    let weighted = mesh
        .skinning
        .as_ref()
        .unwrap()
        .vertices
        .iter()
        .find(|v| v.influences.len() == 2)
        .unwrap();
    let track = DeformKey {
        id: "native".into(),
        time: 0.25,
        offset: 0,
        values: Default::default(),
        interpolation: None,
        vertex_offsets: None,
        influence_offsets: Some(
            vec![MeshInfluenceOffset {
                vertex_id: weighted.vertex_id,
                influence_id: weighted.influences[0].id,
                offset: Vec2 { x: 8., y: 0. },
            }]
            .into(),
        ),
    };
    for m in &mut input.motions {
        Arc::make_mut(&mut m.channels)
            .deforms
            .insert(mesh.id.clone(), vec![track.clone()].into());
    }
    let targets = doc.prepared_evaluation().unwrap().geometry_targets(doc);
    let bind = |i: usize| {
        targets
            .bind(&input.motions[i].channels, |i| &input.meshes[i].mesh)
            .unwrap()
    };
    assert!(Arc::ptr_eq(&bind(0).native()[0], &bind(1).native()[0]));
    let model =
        zipzi_animation::playback::prepare_model(doc, input.clone(), Some(&original)).unwrap();
    assert!(model.shares_geometry(&original));
    let frame = |m: &zipzi_eval::model::CompiledModel, name: &str, t: f32| {
        let mut actor = m.instance();
        actor.select(m.motion_by_name(name).unwrap()).unwrap();
        actor.sample(t).unwrap().positions().to_vec()
    };
    let reference = frame(&model, "motion", 0.5);
    assert_ne!(reference, frame(&original, "motion", 0.5));
    assert_eq!(frame(&model, "motion", 0.), frame(&original, "motion", 0.));
    for reorder_vertices in [false, true] {
        let mut edited = input.clone();
        let mesh = &mut edited.meshes[0].mesh;
        if reorder_vertices {
            mesh.vertex_ids.swap(0, 1);
        } else {
            let skin = Arc::make_mut(mesh.skinning.as_mut().unwrap());
            let vertex = skin
                .vertices
                .iter_mut()
                .find(|v| v.influences.len() == 2)
                .unwrap();
            vertex.influences.swap(0, 1);
        }
        let cold = edited.clone().prepare().unwrap();
        let reused = zipzi_animation::playback::prepare_model(doc, edited, Some(&model)).unwrap();
        for name in ["idle", "motion"] {
            for time in [0., 0.25, 0.5, 1., 0.125] {
                assert_eq!(frame(&reused, name, time), frame(&cold, name, time));
            }
        }
        assert_eq!(frame(&model, "motion", 0.5), reference);
    }
}

#[test]
fn changed_parent_or_weighted_vertex_order_cannot_use_stale_indices() {
    let source = playback_fixture("weighted");
    let doc = source.document();
    let binding = doc.prepared_rig().unwrap().unwrap().binding();
    let input = zipzi_animation::playback::model_input(doc).unwrap();
    let old = input
        .clone()
        .prepare_with_bindings(None, Some(binding), None)
        .unwrap();
    let mut unchanged = old.instance();
    unchanged
        .select(old.motion_by_name("idle").unwrap())
        .unwrap();
    let expected = unchanged.sample(0.5).unwrap().positions().to_vec();
    for parent_edit in [false, true] {
        let mut edited = input.clone();
        if parent_edit {
            edited.rig.bones[1].parent_id = None;
        } else {
            edited.meshes[0].mesh.vertex_ids.swap(0, 1);
        }
        let cold = edited.clone().prepare().unwrap();
        let model = edited
            .prepare_with_bindings(Some(&old), Some(binding), None)
            .unwrap();
        assert_eq!(binding.shares_topology(&model), !parent_edit);
        assert_eq!(binding.shared_mesh_bindings(&model), 0);
        let mut a = model.instance();
        let mut b = cold.instance();
        for (h, m) in [(&mut a, &model), (&mut b, &cold)] {
            h.select(m.motion_by_name("idle").unwrap()).unwrap();
        }
        for t in [0., 0.5, 1., 0.25] {
            assert_eq!(
                a.sample(t).unwrap().positions(),
                b.sample(t).unwrap().positions()
            );
            assert_eq!(a.worlds(), b.worlds());
        }
        assert_eq!(unchanged.sample(0.5).unwrap().positions(), expected);
    }
}

#[cfg(feature = "sdk")]
#[test]
fn full_and_compact_frames_share_one_static_binding_in_either_order() {
    use zipzi_eval::model::Topology;
    for full_first in [true, false] {
        let source = playback_fixture("weighted");
        let snapshot =
            zipzi_sdk::Snapshot::new(source.document().clone(), source.resources().clone())
                .unwrap();
        let source = Model::from_snapshot(&snapshot);
        let doc = source.document();
        let id = &doc.skeletal_motion_by_name("motion").unwrap().id;
        let idle = &doc.skeletal_motion_by_name("idle").unwrap().id;
        let preview = || {
            let mut preview = zipzi_animation::MotionEditingPreview::new(doc);
            preview.sample(Some(idle), 0.5).unwrap();
            preview.evaluate_drawables().unwrap();
            preview.sample(Some(id), 0.5).unwrap();
            preview.evaluate_drawables().unwrap().drawables[0]
                .positions
                .to_vec()
        };
        let start = Topology::build_count();
        let geometry_start = zipzi_eval::model::GeometryTargets::build_count();
        let scalar_start = zipzi_eval::model::ScalarPlan::build_count();
        let before = full_first.then(preview);
        let model = snapshot.compile_playback().unwrap();
        let full = before.unwrap_or_else(preview);
        let binding = doc.prepared_rig().unwrap().unwrap().binding();
        assert!(binding.shares_topology(&model));
        assert_eq!(binding.shared_mesh_bindings(&model), 1);
        let mut first = model.instance();
        let mut second = model.instance();
        for actor in [&mut first, &mut second] {
            actor.select(model.motion(id).unwrap()).unwrap();
            assert_eq!(actor.sample(0.5).unwrap().positions(), full);
        }
        assert_eq!(Topology::build_count() - start, 1);
        assert_eq!(
            zipzi_eval::model::GeometryTargets::build_count() - geometry_start,
            1
        );
        assert_eq!(
            zipzi_eval::model::ScalarPlan::build_count() - scalar_start,
            1
        );
        let loaded =
            GameModel::from_bytes(&source.bake(&Default::default()).unwrap().bytes).unwrap();
        assert!(!binding.shares_topology(&loaded.model));
        let mut game = loaded.model.instance();
        game.select(loaded.model.motion(id).unwrap()).unwrap();
        assert_eq!(game.sample(0.5).unwrap().positions(), full);
    }
}

#[test]
#[cfg(feature = "sdk")]
fn sdk_draft_reuses_the_frozen_model_without_invalidating_pending_work() {
    let source = playback_fixture("weighted");
    let snapshot =
        zipzi_sdk::Snapshot::new(source.document().clone(), source.resources().clone()).unwrap();
    let old = snapshot.compile_playback().unwrap();
    let idle = source.document().skeletal_motion_by_name("idle").unwrap();
    let mut changed = source
        .document()
        .skeletal_motion_by_name("motion")
        .unwrap()
        .clone();
    let id = changed.id.clone();
    let reader = snapshot.clone();
    let worker = std::thread::spawn(move || reader.compile_playback().unwrap());
    let mut session = zipzi_sdk::AuthoringSession::new(snapshot);
    let mut draft = session.begin_draft();
    changed.looping = !changed.looping;
    draft
        .batch(draft.source(), |c| c.replace_motion(changed))
        .unwrap();
    let candidate = draft.read_snapshot().unwrap().snapshot;
    let plan = candidate.compile_playback().unwrap();
    assert!(old.shares_topology(&plan));
    assert!(old.shares_geometry(&plan));
    assert!(old.shares_motion(&plan, &idle.id));
    assert!(!old.shares_motion(&plan, &id));
    assert!(plan.plan(old.motion(&id).unwrap()).is_err());
    session.publish(draft.prepare("Loop").unwrap()).unwrap();
    let published = session.snapshot().compile_playback().unwrap();
    assert!(published.shares_motion(&old, &idle.id));
    assert_eq!(
        published
            .plan(published.motion(&id).unwrap())
            .unwrap()
            .looping(),
        plan.plan(plan.motion(&id).unwrap()).unwrap().looping()
    );
    session.undo(session.version()).unwrap();
    assert!(session
        .snapshot()
        .compile_playback()
        .unwrap()
        .plan(old.motion(&id).unwrap())
        .is_ok());
    assert!(worker
        .join()
        .unwrap()
        .plan(old.motion(&id).unwrap())
        .is_ok());
    assert!(candidate
        .resources()
        .shares_image_table(session.snapshot().resources()));
}

#[test]
fn local_editor_sampling_skips_parameter_physics_and_replays_backward() {
    let workspace = tempfile::tempdir().unwrap();
    let path = fixture()
        .join("../function/playback/hair-v53.zipzi")
        .canonicalize()
        .unwrap();
    let model = Model::open(&path, workspace.path()).unwrap();
    let doc = model.document();
    let id = &doc.motion_order()[0];
    let compiled = model.compile(&Default::default()).unwrap();
    let mut actor = compiled.instance();
    actor.select(compiled.motion(id).unwrap()).unwrap();
    let mut editor = zipzi_animation::MotionEditingPreview::new(doc);
    for tick in [0, 7, 30, 60, 7, 0] {
        let t = tick as f32 / 60.;
        editor.sample(Some(id), t).unwrap();
        let frame = editor.evaluate_drawables().unwrap();
        let actual = actor.sample_editing(t).unwrap();
        for draw in actual.draws() {
            let expected = &frame.drawables[draw.mesh];
            assert_eq!(draw.positions.len(), expected.positions.len());
            assert!(draw
                .positions
                .iter()
                .zip(&expected.positions)
                .all(|(a, b)| (a.x - b.x).abs() < 0.001 && (a.y - b.y).abs() < 0.001));
        }
    }
}

#[test]
fn spine_namespace_mapping_is_explicit_and_rejects_collisions() {
    let source = playback_fixture("weighted");
    let mut options = zipzi_rust::BuildOptions {
        namespace: Some("cast".into()),
        ..Default::default()
    };
    options.mapping.insert("motion/idle".into(), "rest".into());
    let first = source.compile(&options).unwrap();
    assert_eq!(
        first.motion("cast/rest").unwrap(),
        first.motion_by_name("idle").unwrap()
    );
    options
        .mapping
        .insert("motion/motion".into(), "rest".into());
    assert_eq!(
        source.compile(&options).err().unwrap().code,
        "DUPLICATE_RUNTIME_ID"
    );
}

#[cfg(feature = "sdk")]
#[path = "../../zipzi-sdk/examples/function_roundtrip/look.rs"]
mod look;
#[cfg(feature = "sdk")]
#[allow(dead_code)]
#[path = "../../zipzi-sdk/examples/function_roundtrip/smile.rs"]
mod smile;

#[test]
#[cfg(feature = "sdk")]
fn ordered_solver_and_linked_expressions_survive_independent_package_loading() {
    let tmp = tempfile::tempdir().unwrap();
    let path = fixture()
        .join("../function/playback/joy-v53.zipzi")
        .canonicalize()
        .unwrap();
    let io = ProjectIo::new(tmp.path(), ResourceStore::default());
    let (mut session, _) = zipzi_sdk::AuthoringSession::open(&io, &path, || true).unwrap();
    for edit in [smile::create, smile::happy, look::create] {
        let mut draft = session.begin_draft();
        draft.batch(draft.source(), edit).unwrap();
        session.publish(draft.prepare("Function").unwrap()).unwrap();
    }
    let snapshot = session.snapshot();
    let doc = snapshot.document();
    let parameter = |id: &str| doc.parameter_by_runtime_id(id).unwrap().id.as_str();
    let eye = parameter("EyeOpen");
    let smile = parameter("Smile");
    let src = Model::from_snapshot(snapshot);
    let package = src.bake(&Default::default()).unwrap();
    let game = GameModel::from_bytes(&package.bytes).unwrap();
    let mut live = snapshot.compile_playback().unwrap().timeline();
    let mut loaded = game.model.timeline();
    let mut reference = MotionPreview::new(doc);
    reference.set_base_parameter(eye, 1.).unwrap();
    reference.set_base_parameter(smile, 0.8).unwrap();
    reference
        .schedule_expression(&smile::happy_id(10), 0.)
        .unwrap();
    for player in [&mut live, &mut loaded] {
        player.set_parameter(0., eye, Some(1.)).unwrap();
        player.set_parameter(0., smile, Some(0.8)).unwrap();
        player
            .set_expression(0., &smile::happy_id(10), Some(1.))
            .unwrap();
    }
    for tick in (0..=60).chain([17, 0]) {
        let time = tick as f64 / 60.;
        let expected = reference.seek(time as f32).unwrap();
        let a = live.advance_to(time).unwrap();
        let b = loaded.advance_to(time).unwrap();
        assert_eq!(a.positions(), b.positions());
        for id in [eye, smile::CHEEK] {
            assert_eq!(live.parameter(id), loaded.parameter(id));
            assert!(
                (loaded.parameter(id).unwrap() - expected.parameters[id]).abs() < 1e-5,
                "tick {tick} parameter {id}"
            );
        }
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        reference.evaluate_drawables_with_pose(&mut pose).unwrap();
        assert_eq!(loaded.worlds(), pose.worlds);
    }
}

#[test]
fn virtual_motion_target_preserves_typed_issue_across_package_and_snapshot() {
    use zipzi_contract::document::{MotionKey, MotionTrack, MotionTrackTarget};
    let source = reach();
    let mut clip = source
        .document()
        .skeletal_motion_by_name("reach")
        .unwrap()
        .clone();
    let id = clip.id.clone();
    clip.tracks = vec![MotionTrack {
        before_first: zipzi_contract::function::BeforeFirst::Evaluate,
        id: "00000000-0000-4000-8000-000000000d04".into(),
        target: MotionTrackTarget::Unresolved {
            category: "Parameter".into(),
            runtime_id: "VirtualCheek".into(),
        },
        initial: MotionKey {
            id: "00000000-0000-4000-8000-000000000d05".into(),
            time: 0.,
            value: 0.4,
        },
        segments: Default::default(),
        fade_in: None,
        fade_out: None,
        extensions: Default::default(),
    }]
    .into();
    let mut builder = source.document().builder();
    builder.replace_motion(clip).unwrap();
    let doc = builder.freeze().unwrap().state;
    let model = Model::new(doc, source.resources().clone());
    let mut preview = MotionPreview::new(model.document());
    preview.schedule_motion(&id, 0.).unwrap();
    let expected = &preview.advance(0.25).unwrap().diagnostics;
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0].reference, "VirtualCheek");
    let direct = model.compile(&Default::default()).unwrap();
    let game = GameModel::from_bytes(&model.bake(&Default::default()).unwrap().bytes).unwrap();
    for compiled in [&direct, &game.model] {
        let h = compiled.motion(&id).unwrap();
        assert_eq!(
            compiled.motion_issues(h).unwrap().collect::<Vec<_>>(),
            *expected
        );
        let mut actor = compiled.instance();
        actor.select(h).unwrap();
        assert!(actor.sample(0.25).unwrap().draws().len() > 0);
        assert!(actor.parameter("VirtualCheek").is_none());
    }
    assert!(game
        .model
        .motion_issues(direct.motion(&id).unwrap())
        .is_err());
}

#[test]
fn hot_reload_keeps_old_packets_and_rejects_over_budget_texture_bindings() {
    use std::sync::Arc;
    use zipzi_rust::TextureLimits;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let path = dir.join("weighted.json");
    let mut input: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture().join("../playback/weighted.json")).unwrap())
            .unwrap();
    fs::write(
        path.with_extension("atlas"),
        "tile.png\nsize: 8,8\ntile\nbounds: 0,0,8,8\n",
    )
    .unwrap();
    let load = |generation: usize, input: &serde_json::Value| {
        fs::write(&path, serde_json::to_vec(input).unwrap()).unwrap();
        fs::copy(
            fixture().join(format!(
                "../gpu/gpu-package/textures/{}.png",
                generation % 2
            )),
            dir.join("tile.png"),
        )
        .unwrap();
        let source = Model::import_spine(&path).unwrap();
        let output = dir.join(generation.to_string());
        source
            .bake(&Default::default())
            .unwrap()
            .publish(&output)
            .unwrap();
        GameModel::load(&output).unwrap()
    };
    let (first, images) = load(0, &input);
    let old = first.model.downgrade();
    let pixels = Arc::downgrade(&images[0]);
    let motion = first.model.motion_by_name("motion").unwrap();
    let mut actor = first.model.instance();
    actor.select(motion).unwrap();
    let packet = actor.sample(0.5).unwrap().retain();
    let (second, updated) = load(1, &input);
    assert_eq!(first.textures()[0].id, second.textures()[0].id);
    assert_ne!(first.textures()[0].sha256, second.textures()[0].sha256);
    assert_ne!(images[0], updated[0]);
    assert!(second.model.plan(motion).is_err());
    let exact = TextureLimits {
        max_dimension: 8,
        max_rgba_bytes: 256,
        max_encoded_bytes: updated[0].len() as u64,
    };
    GameModel::load_with_limits(&dir.join("1"), exact).unwrap();
    for limit in [
        TextureLimits {
            max_dimension: 7,
            ..exact
        },
        TextureLimits {
            max_rgba_bytes: 255,
            ..exact
        },
        TextureLimits {
            max_encoded_bytes: exact.max_encoded_bytes - 1,
            ..exact
        },
    ] {
        let err = GameModel::load_with_limits(&dir.join("1"), limit)
            .err()
            .unwrap();
        assert_eq!(err.code, "RESOURCE_LIMIT");
        assert_eq!(actor.frame().positions(), packet.view().positions());
    }
    input["animations"]
        .as_object_mut()
        .unwrap()
        .remove("motion");
    let (third, _) = load(2, &input);
    assert!(third.model.motion_by_name("motion").is_err());
    assert!(third.model.motion_by_name("idle").is_ok());
    assert_eq!(
        actor.sample(0.5).unwrap().positions(),
        packet.view().positions()
    );
    drop((first, actor));
    assert!(old.upgrade().is_some());
    assert_eq!(packet.view().draws().next().unwrap().texture, 0);
    assert!(pixels.upgrade().is_some());
    drop((packet, images));
    assert!(old.upgrade().is_none());
    assert!(pixels.upgrade().is_none());
}

#[test]
fn bake_reports_unused_assets_and_rejects_unresolved_mesh_images() {
    use zipzi_core::state::{AssetContent, AssetRecord};
    let source = playback_fixture("weighted");
    let doc = source.document();
    let mut builder = doc.builder();
    let id = "00000000-0000-4000-8000-000000001234";
    builder
        .create_asset(AssetRecord {
            id: id.into(),
            name: "Empty".into(),
            content: AssetContent::Empty,
        })
        .unwrap();
    let native = Model::new(builder.freeze().unwrap().state, source.resources().clone());
    let package = native.bake(&Default::default()).unwrap();
    assert_eq!(package.report.unused_assets, [id]);
    assert_eq!(package.report.motions, 2);
    assert_eq!(package.report.meshes, 1);
    assert_eq!(package.source_textures, doc.asset_order());
    let mut builder = doc.builder();
    let mut used = doc.asset(&doc.asset_order()[0]).unwrap().clone();
    used.content = AssetContent::Unresolved {
        source: "missing.png".into(),
    };
    builder.replace_asset(used).unwrap();
    let broken = Model::new(builder.freeze().unwrap().state, source.resources().clone());
    let error = broken.bake(&Default::default()).err().unwrap();
    assert!(error.message.contains(&doc.asset_order()[0]));
    assert!(error.message.contains(&doc.mesh_order()[0]));
}

#[test]
fn terminal_path_updates_motion_space_skinning() {
    let m = path_chain("", true);
    let d = m.document();
    let mut edit = d.builder();
    let mut bone = d.rig().unwrap().bones[2].clone();
    assert_eq!(bone.name, "a");
    bone.motion_space = Some(
        zipzi_core::skeleton::MotionSpace {
            neutral: [0., 0., 1., 0., 0., 1.],
        }
        .into(),
    );
    edit.replace_bone(bone, None).unwrap();
    let doc = edit.freeze().unwrap().state;
    let source = Model::new(doc.clone(), m.resources().clone());
    let compiled = source.compile(&Default::default()).unwrap();
    let mut player = compiled.instance();
    let actual = player.sample(0.).unwrap().positions().to_vec();
    let mut frame = zipzi_core::DrawableFrame::default();
    zipzi_core::evaluation::evaluate_frame(&doc, &Default::default(), &mut frame)
        .into_result()
        .unwrap();
    let expected = &frame.drawables[0].positions;
    assert!(expected[0].x > 1.);
    assert_eq!(&actual, expected);
}

#[test]
fn mixed_intervals_and_restricted_time_survive_loading_without_the_source() {
    use std::sync::Arc;
    use zipzi_contract::{
        document::{MotionCurve, MotionKey, MotionPoint, MotionSegment},
        function::BeforeFirst,
        skeleton::{BoneChannel, Channel},
    };
    let bytes = {
        let source = reach();
        let mut motion = source
            .document()
            .skeletal_motion_by_name("reach")
            .unwrap()
            .clone();
        motion.restricted_beziers = true;
        let tracks = &mut Arc::make_mut(&mut motion.skeletal.as_mut().unwrap().channels).scalars;
        let track = tracks
            .iter_mut()
            .find(|t| t.channel == Channel::Bone(BoneChannel::X))
            .unwrap();
        let p = |time, value| MotionPoint { time, value };
        track.before_first = BeforeFirst::Evaluate;
        track.curve.initial = p(0.2, 2.);
        let mut end = track.curve.segments[0].end.clone();
        end.value = 202.;
        track.curve.segments = Arc::new(vec![
            MotionSegment::new(
                MotionKey {
                    id: "00000000-0000-4000-8000-000000000012".into(),
                    time: 0.6,
                    value: 102.,
                },
                MotionCurve::Bezier {
                    control1: p(0.24, 2.),
                    control2: p(0.28, 102.),
                    preset: None,
                },
            ),
            MotionSegment::new(
                end,
                MotionCurve::UniformCubic {
                    control1: p(0.6 + 0.4 / 3., 102.),
                    control2: p(1. - 0.4 / 3., 202.),
                },
            ),
        ]);
        let mut draft = source.document().builder();
        draft.replace_motion(motion).unwrap();
        Model::new(draft.freeze().unwrap().state, source.resources().clone())
            .bake(&Default::default())
            .unwrap()
            .bytes
    };
    let compiled = GameModel::from_bytes(&bytes).unwrap().model;
    let mut actor = compiled.instance();
    actor
        .select(compiled.motion_by_name("reach").unwrap())
        .unwrap();
    let root = compiled
        .bones()
        .iter()
        .position(|b| b.name == "root")
        .unwrap();
    for (time, expected) in [
        (0.7, 118.),
        (0.3, 17.625),
        (0.6, 102.),
        (0., 2.),
        (0.9, 186.),
        (0.2, 2.),
    ] {
        actor.sample(time).unwrap();
        let actual = actor.worlds()[root].origin[0];
        assert!(
            (actual - expected).abs() < 1e-4,
            "at {time}: {actual} vs {expected}"
        );
    }
}

#[test]
fn weighted_local_raw_and_scheduled_zero_boundaries() {
    let source = playback_fixture("weighted");
    let mut input = zipzi_animation::playback::model_input(source.document()).unwrap();
    let motion = input
        .motions
        .iter_mut()
        .find(|m| m.name == "motion")
        .unwrap();
    motion.looping = true;
    motion.fps = 30.;
    let model = input.prepare().unwrap();
    let h = model.motion_by_name("motion").unwrap();
    let clip = model.plan(h).unwrap();
    assert_eq!(
        (clip.duration(), clip.playback_period()),
        (1., 1. + 1. / 30.)
    );
    let mut raw = model.instance();
    raw.select(h).unwrap();
    raw.advance(0.).unwrap();
    assert_eq!(raw.events().map(|(_, e)| e.time).collect::<Vec<_>>(), [0.]);
    raw.sample(0.5).unwrap();
    assert_eq!(raw.events().count(), 0);

    let mut scheduled = model.interactive_timeline(17);
    scheduled
        .schedule(0., zipzi_rust::Activation::immediate(h))
        .unwrap();
    scheduled.advance(0.).unwrap();
    assert_eq!(scheduled.events().count(), 0);
    let mut restored = scheduled.fork().unwrap();
    for timeline in [&mut scheduled, &mut restored] {
        timeline.advance(2.6).unwrap();
        assert_eq!(
            timeline
                .events()
                .map(|e| (e.cycle, e.event.skeletal.as_ref().unwrap().int))
                .collect::<Vec<_>>(),
            [
                (0, 1),
                (0, 2),
                (1, 0),
                (1, 1),
                (1, 2),
                (2, 0),
                (2, 1),
                (2, 2)
            ]
        );
    }
    assert_eq!(scheduled.worlds(), restored.worlds());
    assert_eq!(scheduled.frame().positions(), restored.frame().positions());
}

#[test]
fn zero_duration_force_loop_completes_once() {
    use zipzi_rust::{Activation, LifecycleKind::*, LoopMode};
    let source = playback_fixture("weighted");
    let mut input = zipzi_animation::playback::model_input(source.document()).unwrap();
    let idle = input.motions.iter_mut().find(|m| m.name == "idle").unwrap();
    idle.duration = 0.;
    idle.channels = Default::default();
    let m = input.prepare().unwrap();
    let mut a = Activation::immediate(m.motion_by_name("idle").unwrap());
    a.looping = LoopMode::Loop;
    let mut clock = m.timeline();
    clock.schedule(0., a).unwrap();
    clock.advance_to(0.).unwrap();
    assert_eq!(
        clock.lifecycle().iter().map(|v| v.kind).collect::<Vec<_>>(),
        [Started, Completed, Ended]
    );
    clock.advance_to(2.).unwrap();
    assert!(clock.lifecycle().is_empty());
}

#[test]
fn spatial_package_matches_fresh_input_after_ik_and_deform() {
    let source = playback_fixture("spatial");
    let package = source.bake(&Default::default()).unwrap();
    assert_eq!(package.bytes.as_slice(), include_bytes!("data/spatial.zzr"));
    let direct = source.compile(&Default::default()).unwrap();
    let reloaded = GameModel::from_bytes(&package.bytes).unwrap().model;
    let mut clocks = [&direct, &reloaded].map(|m| {
        let mut clock = m.timeline();
        clock
            .schedule(
                0.,
                zipzi_rust::Activation::immediate(m.motion_by_name("move").unwrap()),
            )
            .unwrap();
        clock
    });
    for t in [0., 0.23, 0.75, 0.1, 0.75] {
        let [a, b] = clocks.each_mut().map(|c| {
            c.advance_to(t).unwrap();
            c.pose().unwrap()
        });
        assert_eq!(a.worlds(), b.worlds());
        assert_eq!(a.sockets(), b.sockets());
        assert_eq!(a.hits(), b.hits());
    }
}

#[test]
#[ignore = "requires ZIPZI_MAO_MODEL3 and ZIPZI_SPINEBOY_JSON"]
fn local_spatial_catalog_and_source_rebinding() {
    use zipzi_rust::{Lookup, ObjectKind};
    let path = PathBuf::from(std::env::var_os("ZIPZI_MAO_MODEL3").unwrap());
    let mut previous = None;
    for _ in 0..2 {
        let source = Model::import_model3(&path).unwrap();
        let package = source.bake(&Default::default()).unwrap();
        let game = GameModel::from_bytes(&package.bytes).unwrap().model;
        let mut a = game.instance();
        let eye = game
            .bind(ObjectKind::Parameter, Lookup::RuntimeId("ParamEyeLOpen"))
            .unwrap();
        a.set_bound_parameter(eye, Some(0.5)).unwrap();
        a.sample_layers(&[]).unwrap();
        let id = game.bound_id(eye).unwrap();
        assert_eq!(a.parameter(id), Some(0.5));
        if let Some(old) = previous.replace(eye) {
            assert!(matches!(
                game.bound_id(old).unwrap_err().code.as_str(),
                "STALE_HANDLE" | "FOREIGN_HANDLE"
            ));
        }
        let pose = a.pose().unwrap();
        assert_eq!(
            pose.hits()
                .iter()
                .map(|h| (
                    h.name.as_str(),
                    game.meshes()
                        .nth(h.mesh.unwrap())
                        .unwrap()
                        .runtime_id
                        .as_str()
                ))
                .collect::<Vec<_>>(),
            [("", "HitAreaHead"), ("", "HitAreaBody")]
        );
    }
    let path = PathBuf::from(std::env::var_os("ZIPZI_SPINEBOY_JSON").unwrap());
    let source = Model::import_spine(&path).unwrap();
    let m = GameModel::from_bytes(&source.bake(&Default::default()).unwrap().bytes)
        .unwrap()
        .model;
    let mut clock = m.timeline();
    let slot = m.slots().iter().find(|s| s.name == "head-bb").unwrap();
    let head = slot.placeholders.iter().find(|p| p.name == "head").unwrap();
    clock
        .schedule(
            0.,
            zipzi_rust::Activation::immediate(m.motion_by_name("walk").unwrap()),
        )
        .unwrap();
    clock.set_attachment(0., &slot.id, Some(&head.id)).unwrap();
    clock.advance_to(0.6).unwrap();
    assert!(clock.events().count() > 0);
    assert!(clock
        .pose()
        .unwrap()
        .hits()
        .iter()
        .any(|h| h.points.len() == 6));
}

fn model3_fixture(root: &std::path::Path, mut references: serde_json::Value) -> PathBuf {
    let source = fixture().join("../external_v50");
    for name in ["model.moc3", "texture_00.png"] {
        fs::copy(source.join(name), root.join(name)).unwrap();
    }
    references["Moc"] = "model.moc3".into();
    references["Textures"] = serde_json::json!(["texture_00.png"]);
    let path = root.join("model.model3.json");
    fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "Version":3, "HitAreas":[], "FileReferences": references
        }))
        .unwrap(),
    )
    .unwrap();
    path
}

fn repeated_expressions(root: &std::path::Path) -> Model {
    fs::write(
        root.join("smile.exp3.json"),
        r#"{"Type":"Live2D Expression","Parameters":[{"Id":"ParamX","Value":0.5}]}"#,
    )
    .unwrap();
    let path = model3_fixture(
        root,
        serde_json::json!({
            "Expressions":[
                {"Name":"Smile","File":"smile.exp3.json"},
                {"Name":"Grin","File":"smile.exp3.json"},
                {"Name":"Smile","File":"smile.exp3.json"}
            ]
        }),
    );
    Model::import_model3(&path).unwrap()
}

#[test]
fn model3_renaming_and_reusing_a_name_keeps_original_registration_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let imported = repeated_expressions(tmp.path());
    let expected = imported.compile(&Default::default()).unwrap();
    let doc = imported.document();
    let mut builder = doc.builder();
    for (i, name) in ["Renamed", "Smile"].into_iter().enumerate() {
        let mut asset = doc.expression(&doc.expression_order()[i]).unwrap().clone();
        asset.name = name.into();
        builder.replace_expression(asset).unwrap();
    }
    let edited = builder.freeze().unwrap().state;
    let native = tmp.path().join("edited.zipzi");
    let work = tmp.path().join("assets");
    ProjectIo::new(&work, ResourceStore::default())
        .save(&edited, imported.resources(), &native, None, || true)
        .unwrap();
    let reopened = Model::open(&native, &work).unwrap();
    let package = reopened.bake(&Default::default()).unwrap();
    let game = GameModel::from_bytes(&package.bytes).unwrap().model;
    assert_eq!(
        game.expression_registrations(),
        expected.expression_registrations()
    );
    assert_eq!(
        game.expression_registrations()
            .iter()
            .map(|r| game.expressions()[r.asset].name.as_str())
            .collect::<Vec<_>>(),
        ["Renamed", "Smile", "Renamed"]
    );
}

#[test]
fn model3_expression_registrations_survive_native_save_and_bake() {
    use zipzi_rust::{ExpressionTransition, Lookup, ObjectKind};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let imported = repeated_expressions(root);
    let native = root.join("test.zipzi");
    let work = root.join("assets");
    ProjectIo::new(&work, ResourceStore::default())
        .save(
            imported.document(),
            imported.resources(),
            &native,
            None,
            || true,
        )
        .unwrap();
    let reopened = Model::open(&native, &work).unwrap();
    let compiled = imported.compile(&Default::default()).unwrap();
    let package = reopened.bake(&Default::default()).unwrap();
    let game = GameModel::from_bytes(&package.bytes).unwrap().model;
    assert_eq!(
        compiled.expression_registrations(),
        game.expression_registrations()
    );
    assert_eq!(game.hit_areas(), Some([].as_slice()));
    assert_eq!(package.report.expressions, 2);
    assert_eq!(package.report.expression_registrations, 3);
    assert_eq!(game.expressions().len(), 2);
    let records = game.expression_registrations();
    assert_eq!(
        records.iter().map(|r| r.asset).collect::<Vec<_>>(),
        [0, 1, 0]
    );
    assert_ne!(records[0].id, records[2].id);
    assert_eq!(
        game.bind(ObjectKind::Expression, Lookup::Name("Smile"))
            .unwrap_err()
            .code,
        "AMBIGUOUS_BINDING"
    );
    for i in [0, 2] {
        let binding = game
            .bind(ObjectKind::Expression, Lookup::Id(&records[i].id))
            .unwrap();
        assert_eq!(game.bound_id(binding).unwrap(), records[i].id);
        let mut clock = game.timeline();
        clock
            .switch_expression(0., Some(binding), ExpressionTransition::Immediate)
            .unwrap();
        clock.advance_to(0.).unwrap();
        let param = game
            .bind(ObjectKind::Parameter, Lookup::RuntimeId("ParamX"))
            .unwrap();
        assert_eq!(clock.parameter(game.bound_id(param).unwrap()), Some(0.5));
    }
}

#[test]
fn model3_expression_crossfade_is_continuous_as_the_outgoing_layer_retires() {
    use zipzi_rust::{ExpressionTransition, Lookup, ObjectKind};
    for blend in ["Add", "Overwrite"] {
        let tmp = tempfile::tempdir().unwrap();
        for (file, value) in [("a.exp3.json", -0.5), ("b.exp3.json", 0.5)] {
            fs::write(
                tmp.path().join(file),
                serde_json::json!({
                    "Type":"Live2D Expression","FadeOutTime":0.5,"FadeInTime":1.,
                    "Parameters":[{"Id":"ParamX","Value":value,"Blend":blend}]
                })
                .to_string(),
            )
            .unwrap();
        }
        let path = model3_fixture(
            tmp.path(),
            serde_json::json!({
                "Expressions":[{"Name":"A","File":"a.exp3.json"},{"Name":"B","File":"b.exp3.json"}]
            }),
        );
        let model = Model::import_model3(&path).unwrap();
        let package = model.bake(&Default::default()).unwrap();
        let game = GameModel::from_bytes(&package.bytes).unwrap().model;
        let binding = |name| {
            game.bind(ObjectKind::Expression, Lookup::Name(name))
                .unwrap()
        };
        let mut t = game.timeline();
        t.switch_expression(0., Some(binding("A")), ExpressionTransition::Immediate)
            .unwrap();
        t.switch_expression(1., Some(binding("B")), ExpressionTransition::Fade)
            .unwrap();
        let eye = game
            .bind(ObjectKind::Parameter, Lookup::RuntimeId("ParamX"))
            .unwrap();
        let id = game.bound_id(eye).unwrap();
        for at in [1., 1.25, 1.499, 1.5, 1.501, 2., 1.25] {
            t.advance_to(at).unwrap();
            let elapsed = at - 1.;
            let ease = |t: f64| (1. - (t.min(1.) * std::f64::consts::PI).cos()) / 2.;
            let expected = 0.5 * (ease(elapsed) - (1. - ease(elapsed * 2.)));
            let actual = f64::from(t.parameter(id).unwrap());
            assert!(
                (actual - expected).abs() < 1e-5,
                "{blend} {at}: {actual} vs {expected}"
            );
        }
    }
}

#[test]
fn model3_bake_reports_each_missing_declared_file() {
    let tmp = tempfile::tempdir().unwrap();
    let path = model3_fixture(
        tmp.path(),
        serde_json::json!({
            "Motions":{"Idle":[{"File":"missing.motion3.json"}]},
            "Physics":"missing.physics3.json"
        }),
    );
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_zipzi-bake"))
        .arg(path)
        .arg(tmp.path().join("out"))
        .output()
        .unwrap();
    let log = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{log}");
    for (code, file) in [
        ("MISSING_MOTION_ATTACHMENT", "missing.motion3.json"),
        ("MISSING_PHYSICS_ATTACHMENT", "missing.physics3.json"),
    ] {
        assert!(
            log.lines()
                .any(|line| line.contains(code) && line.contains(file)),
            "{log}"
        );
    }
}

#[test]
fn baked_v53_uniform_scale_keeps_both_track_fades() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("scale.zipzi");
    fs::write(
        &path,
        include_bytes!("../../../fixtures/function/legacy/v53/scale-fade_in.zipzi"),
    )
    .unwrap();
    let source = Model::open(&path, tmp.path()).unwrap();
    let baked = source.bake(&Default::default()).unwrap();
    let model = GameModel::from_bytes(&baked.bytes).unwrap().model;
    let mut player = model.timeline();
    let motion = model.motion(&source.document().motion_order()[0]).unwrap();
    player
        .schedule(0., zipzi_rust::Activation::new(motion))
        .unwrap();
    player.advance_to(0.).unwrap();
    player.advance_to(0.1).unwrap();
    let elapsed = f64::from(player.layer_envelope(0).unwrap().elapsed);
    let expected =
        1. + (9. + elapsed * 10.) * (0.5 - 0.5 * (std::f64::consts::PI * elapsed / 0.2).cos());
    let bone = &player.worlds()[0];
    for [x, y] in [bone.x_axis, bone.y_axis] {
        assert!((x.hypot(y) - expected).abs() < 1e-4);
    }
}
