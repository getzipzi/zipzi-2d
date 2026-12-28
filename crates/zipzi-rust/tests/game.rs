//! Exercises an exported asset with the game's default dependency graph.
//! This fixture was baked from fixtures/spine_compat/reach-4.2.json.
use zipzi_rust::{Activation, GameModel};

const ASSET: &[u8] = include_bytes!("data/reach.zzr");

#[test]
fn standalone_players_share_a_clip_but_keep_separate_clocks() {
    fn shareable<T: Send + Sync>() {}
    shareable::<GameModel>();
    shareable::<zipzi_rust::Instance>();
    let compiled = GameModel::from_bytes(ASSET).unwrap().model;
    let h = compiled.motion_by_name("reach").unwrap();
    let clip = compiled.plan(h).unwrap();
    assert_eq!(compiled.bones().len(), 2);
    assert_eq!(compiled.texture_ids().len(), 1);
    assert_eq!(clip.events_between(None, 0.5)[0].value, "tap");
    assert!(clip.events_between(Some(0.5), 1.).is_empty());
    let mut first = compiled.instance();
    first.select(h).unwrap();
    let mut second = first.fork().unwrap();
    drop(compiled);
    let pose = first.sample_playback(0.5).unwrap();
    let other = second.sample(0.).unwrap();
    assert_ne!(pose.positions(), other.positions());
    let tile = pose.draws().next().unwrap();
    assert_eq!(
        (tile.texture, tile.uvs.len(), tile.indices.len()),
        (0, 4, 6)
    );
    assert_eq!(first.time(), 0.5);
    assert_eq!(second.time(), 0.);
    for bad in [-1., f64::INFINITY, f64::NAN] {
        assert!(first.sample_playback(bad).is_err());
        assert_eq!(first.time(), 0.5);
    }
}

#[test]
fn incompatible_or_truncated_clips_are_rejected() {
    for end in 0..ASSET.len() {
        assert!(GameModel::from_bytes(&ASSET[..end]).is_err());
    }
    for i in [0, 6, 8, 23] {
        let mut corrupt = ASSET.to_vec();
        corrupt[i] ^= 1;
        assert!(GameModel::from_bytes(&corrupt).is_err());
    }
    let mut corrupt = ASSET.to_vec();
    corrupt.push(0);
    assert!(GameModel::from_bytes(&corrupt).is_err());
}

#[test]
fn progress_counts_grid_steps_without_rounding_up_exact_ticks() {
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let mut clock = model.timeline();
    let tick = 31_f64 / 60.;
    for (target, total) in [(0., 0), (tick, 31), (tick.next_up(), 32)] {
        let mut last = None;
        clock
            .advance_to_with_progress(target, |step, end| {
                assert_eq!(end, total);
                last = Some(step);
                true
            })
            .unwrap();
        assert_eq!(last, Some(total));
    }
    let limit = 1_000_000_f64 / 60.;
    let error = clock
        .advance_to_with_progress(limit, |step, end| {
            assert_eq!((step, end), (32, 1_000_000));
            false
        })
        .err()
        .unwrap();
    assert_eq!(error.code, "PLAYBACK_CANCELLED");
    assert_eq!(clock.time(), tick.next_up());
    let error = clock
        .advance_to_with_progress(limit.next_up(), |_, _| panic!("invalid time"))
        .err()
        .unwrap();
    assert_eq!(error.code, "INVALID_TIME");
    assert_eq!(clock.time(), tick.next_up());
}

#[test]
fn scheduled_start_distinguishes_realtime_and_grid_and_preserves_delivery() {
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let h = model.motion_by_name("reach").unwrap();
    let mut clock = model.timeline();
    clock.schedule(0.25, Activation::immediate(h)).unwrap();
    let mut grid = clock.fork().unwrap();
    clock.advance(0.5).unwrap();
    assert_eq!(clock.layers()[0].time, 0.);
    for _ in 0..30 {
        grid.advance(1. / 60.).unwrap();
    }
    assert_eq!(grid.layers()[0].time, 0.25);
    let mut replay = model.timeline();
    replay.schedule(0.25, Activation::immediate(h)).unwrap();
    replay.seek(0.5).unwrap();
    assert_eq!(replay.layers()[0].time, 0.25);
    let mut rewind = replay.fork().unwrap();
    let restore = replay.snapshot();
    let old = replay.frame().retain();
    let mut visited = Vec::new();
    // Tick 45 queues the event. Aborting at tick 46 must not consume it.
    let error = replay
        .advance_to_with_progress(0.757, |tick, end| {
            visited.push(tick);
            tick != end
        })
        .err()
        .unwrap();
    assert_eq!(error.code, "PLAYBACK_CANCELLED");
    assert_eq!(visited, (31..=46).collect::<Vec<_>>());
    assert_eq!(replay.time(), 0.5);
    assert_eq!(replay.frame().positions(), old.view().positions());
    assert_eq!(replay.events().count(), 0);
    let mut hidden = replay.fork().unwrap();
    hidden.advance_hidden_to(0.757).unwrap();
    assert_eq!(hidden.events().count(), 1);
    assert!(!hidden.has_current_frame());
    let frame = replay.advance_to(0.757).unwrap().positions().to_vec();
    assert_eq!(hidden.advance_to(0.757).unwrap().positions(), frame);
    assert!(hidden.has_current_frame());
    assert_eq!(hidden.events().count(), 0);
    assert_eq!(replay.events().count(), 1);
    replay.advance_to(0.76).unwrap();
    assert_eq!(replay.events().count(), 0);
    replay.restore(&restore).unwrap();
    for n in 31..=45 {
        rewind.advance_to(n as f64 / 60.).unwrap();
    }
    assert_eq!(rewind.events().count(), 1);
    assert_eq!(replay.advance_to(0.757).unwrap().positions(), frame);
    assert_eq!(rewind.advance_to(0.757).unwrap().positions(), frame);
    assert_eq!(rewind.events().count(), 0);
    assert!(rewind.advance_to(f64::NAN).is_err());
    assert_eq!(rewind.frame().positions(), frame);
    rewind.seek(0.75).unwrap();
    assert_eq!(rewind.events().count(), 0);
    assert_eq!(rewind.frame_events().count(), 1);
    let saved = rewind.snapshot();
    rewind.advance_to(0.75).unwrap();
    assert_eq!(rewind.frame_events().count(), 1);
    assert_eq!(rewind.events().count(), 0);
    rewind.advance_to(0.8).unwrap();
    assert_eq!(rewind.frame_events().count(), 0);
    rewind.restore(&saved).unwrap();
    assert_eq!(rewind.frame_events().count(), 1);
    assert_eq!(rewind.events().count(), 0);
    let mut actor = model.instance();
    actor.select(h).unwrap();
    actor.advance_to(0.5_f64.next_down()).unwrap();
    assert_eq!(actor.events().count(), 0);
    actor.advance_to(0.5).unwrap();
    assert_eq!(actor.events().count(), 1);
    let other = GameModel::from_bytes(ASSET).unwrap().model;
    assert!(other.timeline().restore(&restore).is_err());
}

#[test]
fn simultaneous_activations_have_distinct_event_owners_and_reversible_overrides() {
    use zipzi_rust::BoneChannel;
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let mut clock = model.timeline();
    let mut start = Activation::immediate(model.motion_by_name("reach").unwrap());
    let first = clock.schedule(0., start).unwrap();
    start.lane = 1;
    let second = clock.schedule(0., start).unwrap();
    clock.advance(0.).unwrap();
    clock.advance(0.5).unwrap();
    assert_eq!(
        clock.events().map(|e| e.activation).collect::<Vec<_>>(),
        [first, second]
    );
    let mut actor = model.instance();
    let normal = actor
        .sample_layers(clock.layers())
        .unwrap()
        .positions()
        .to_vec();
    assert_eq!(normal, clock.frame().positions());
    let root = &model.bones()[0].id;
    actor.set_bone(root, BoneChannel::X, Some(18.)).unwrap();
    let copy = actor
        .sample_layers(clock.layers())
        .unwrap()
        .positions()
        .to_vec();
    assert_ne!(copy, normal);
    assert_eq!(actor.fork().unwrap().frame().positions(), copy);
    actor.set_bone(root, BoneChannel::X, None).unwrap();
    assert_eq!(
        actor.sample_layers(clock.layers()).unwrap().positions(),
        normal
    );
}

#[test]
fn host_shards_preserve_draw_order_event_ownership_and_resource_boundaries() {
    use zipzi_rust::{advance_batch, FrameBuffers};
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let other = GameModel::from_bytes(ASSET).unwrap().model;
    let create = || {
        (0..12)
            .map(|i| {
                let model = if i < 7 { &model } else { &other };
                let mut a = model.instance();
                a.select(model.motion_by_name("reach").unwrap()).unwrap();
                a
            })
            .collect::<Vec<_>>()
    };
    let mut serial = create();
    let mut parallel = create();
    let times: Vec<_> = (0..12)
        .map(|i| if i % 2 == 0 { 0.25 } else { 0.5 })
        .collect();
    let mut a = vec![Ok(()); 12];
    let mut b = a.clone();
    advance_batch(&mut serial, &times, &mut a).unwrap();
    std::thread::scope(|s| {
        for ((shard, t), out) in parallel
            .chunks_mut(3)
            .zip(times.chunks(3))
            .zip(b.chunks_mut(3))
        {
            s.spawn(move || advance_batch(shard, t, out).unwrap());
        }
    });
    assert!(a.iter().chain(&b).all(Result::is_ok));
    let collect = |actors: &[zipzi_rust::Instance]| {
        let mut data = FrameBuffers::default();
        for (i, actor) in actors.iter().enumerate() {
            data.append(actor.frame()).unwrap();
            assert_eq!(actor.events().count(), i % 2);
        }
        data
    };
    let buffers = collect(&serial);
    assert_eq!(buffers, collect(&parallel));
    assert_eq!(buffers.positions.len(), 48);
    assert_eq!(buffers.indices.len(), 72);
    assert_eq!(buffers.batches.len(), 2);
    assert_eq!(buffers.batches[0].indices, 0..42);
    assert!(advance_batch(&mut serial, &times[..11], &mut a).is_err());
}

#[test]
fn reading_frame_zero_does_not_change_canonical_activation_or_dispatch() {
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let mut direct = model.timeline();
    direct
        .schedule(
            0.,
            zipzi_rust::Activation::immediate(model.motion_by_name("reach").unwrap()),
        )
        .unwrap();
    let mut viewed = direct.fork().unwrap();
    viewed.advance_to(0.).unwrap();
    for tick in 1..=60 {
        let t = tick as f64 / 60.;
        assert_eq!(
            viewed.advance_to(t).unwrap().positions(),
            direct.advance_to(t).unwrap().positions()
        );
        assert_eq!(viewed.layers()[0].time, direct.layers()[0].time);
        assert_eq!(viewed.events().count(), direct.events().count());
    }
}

#[test]
fn enqueue_at_current_tick_does_not_redeliver_finished_actions() {
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let act = Activation::immediate(model.motion_by_name("reach").unwrap());
    let mut t = model.timeline();
    t.schedule(0., act).unwrap();
    t.advance_to(2.).unwrap();
    assert_eq!(
        t.events()
            .map(|e| e.event.value.as_str())
            .collect::<Vec<_>>(),
        ["tap"]
    );
    assert!(t.layers().is_empty());
    let second = t.schedule(2., act).unwrap();
    let mut restored = t.fork().unwrap();
    t.advance_to(2.).unwrap();
    assert_eq!(t.events().count(), 0);
    // Both a repeated display and a direct jump from a saved checkpoint
    // must deliver exactly the new activation's tap.
    for clock in [&mut t, &mut restored] {
        clock.advance_to(2.5).unwrap();
        assert_eq!(
            clock
                .events()
                .map(|e| (e.activation, e.event.value.as_str()))
                .collect::<Vec<_>>(),
            [(second, "tap")]
        );
        clock.advance_to(2.5).unwrap();
        assert_eq!(clock.events().count(), 0);
        assert_eq!(clock.frame_events().count(), 1);
    }
}

#[test]
fn enqueue_at_current_tick_has_the_same_clock_as_replay() {
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let act = Activation::immediate(model.motion_by_name("reach").unwrap());
    let mut t = model.timeline();
    t.advance_to(0.25).unwrap();
    t.schedule(0.25, act).unwrap();
    t.advance_to(0.75).unwrap();
    let forward = (t.layers()[0].time, t.events().count());
    t.seek(0.75).unwrap();
    let replay = (t.layers()[0].time, t.frame_events().count());
    assert_eq!(t.events().count(), 0);
    assert_eq!(replay, (0.5, 1));
    assert_eq!(forward, replay);
}

#[test]
fn interpolated_ticks_keep_events_and_full_poses_on_the_original_clock() {
    use zipzi_rust::{Lookup, ObjectKind, Vec2};
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let head = model
        .bind(ObjectKind::Part, Lookup::Id(&model.parts()[0].id))
        .unwrap();
    let mut full = model.timeline();
    full.schedule(
        0.,
        Activation::immediate(model.motion_by_name("reach").unwrap()),
    )
    .unwrap();
    full.set_part_opacity(5. / 60., head, Some(0.25)).unwrap();
    let mut player = full.fork().unwrap();
    let mut previous: Vec<Vec2> = Vec::new();
    let mut skipped = Vec::new();
    let mut deliveries = 0;
    for tick in 1..=61 {
        let t = tick as f64 / 60.;
        let exact = full.advance_to(t).unwrap().positions().to_vec();
        let shown = player.advance_interpolated_tick(tick).unwrap().retain();
        let expected = if tick % 2 == 0 {
            assert!(!player.has_current_frame());
            skipped = exact;
            previous.clone()
        } else {
            assert!(player.has_current_frame());
            assert_eq!(player.frame().positions(), exact);
            let result = if tick == 1 {
                exact.clone()
            } else if tick == 3 || tick == 61 {
                // Startup and an attachment change need the actual middle sample.
                skipped.clone()
            } else {
                previous
                    .iter()
                    .zip(&exact)
                    .map(|(a, b)| Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5))
                    .collect()
            };
            previous = exact;
            result
        };
        assert_eq!(shown.view().positions(), expected, "tick {tick}");
        if tick == 5 {
            assert_eq!(
                shown.view().draws().next().unwrap().appearance.opacity,
                0.625
            );
        }
        assert_eq!(player.time(), t);
        assert_eq!(player.lifecycle(), full.lifecycle());
        assert_eq!(player.events().count(), full.events().count());
        deliveries += player.events().count();
        assert_eq!(
            player.advance_interpolated_tick(tick).unwrap().positions(),
            expected
        );
        assert_eq!(player.events().count(), 0);
        assert!(player.lifecycle().is_empty());
    }
    assert_eq!(deliveries, 1);
}

#[test]
fn interpolated_playback_restarts_after_jumps_hidden_steps_or_exact_sampling() {
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let mut player = model.timeline();
    player
        .schedule(
            0.,
            Activation::immediate(model.motion_by_name("reach").unwrap()),
        )
        .unwrap();
    let mut full = player.fork().unwrap();
    for tick in [5, 6, 7] {
        player.advance_interpolated_tick(tick).unwrap();
    }
    let snapshot = player.snapshot();
    let exact = |player: &mut zipzi_rust::Timeline, full: &mut zipzi_rust::Timeline, tick| {
        assert_eq!(
            player.advance_interpolated_tick(tick).unwrap().positions(),
            full.advance_to(tick as f64 / 60.).unwrap().positions()
        );
        assert!(player.has_current_frame());
    };
    exact(&mut player, &mut full, 10);
    exact(&mut player, &mut full, 4);
    player.restore(&snapshot).unwrap();
    exact(&mut player, &mut full, 8);
    player.advance_hidden_to(9. / 60.).unwrap();
    exact(&mut player, &mut full, 10);
    player.advance_interpolated_tick(11).unwrap();
    player.advance_to(11. / 60.).unwrap();
    exact(&mut player, &mut full, 12);
    player
        .set_attachment(12. / 60., &model.slots()[0].id, None)
        .unwrap();
    assert_eq!(
        player.advance_interpolated_tick(12).unwrap().draws().len(),
        0
    );
}

#[test]
fn interpolated_playback_preserves_single_tick_attachment_changes_and_retries() {
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let mut player = model.timeline();
    player
        .set_attachment(11. / 60., &model.slots()[0].id, None)
        .unwrap();
    player.clear_overrides(12. / 60.).unwrap();
    assert!(player.advance_interpolated_tick(u64::MAX).is_err());
    assert_eq!(
        player.advance_interpolated_tick(0).unwrap().draws().len(),
        1
    );
    for (tick, count) in [(10, 1), (11, 1), (12, 0), (12, 0), (13, 1)] {
        assert_eq!(
            player
                .advance_interpolated_tick(tick)
                .unwrap()
                .draws()
                .len(),
            count
        );
        assert!(player.advance_interpolated_tick(u64::MAX).is_err());
        assert_eq!(player.time(), tick as f64 / 60.);
    }
}

#[test]
fn attachment_holds_until_the_f64_key() {
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let motion = model.motion_by_name("reach").unwrap();
    let mut actor = model.instance();
    actor.select(motion).unwrap();
    let mut clock = model.timeline();
    clock.schedule(0., Activation::immediate(motion)).unwrap();
    // The scheduled activation starts on the first positive grid step.
    let end = 61_f64 / 60.;
    for (raw, scheduled, count) in [
        (
            1_f32.next_down() as f64,
            (61_f32 / 60.).next_down() as f64,
            1,
        ),
        (1_f64.next_down(), end.next_down(), 1),
        (1., end, 0),
    ] {
        assert_eq!(actor.advance_to(raw).unwrap().draws().len(), count);
        assert_eq!(
            clock.advance_to(scheduled).unwrap().draws().len(),
            count,
            "scheduled={scheduled:?}"
        );
    }
    assert_eq!(actor.advance_to(1_f64.next_up()).unwrap().draws().len(), 0);
    // The scheduled clip retires after the last keyed sample.
    clock.advance_to(end.next_up()).unwrap();
    assert!(clock.layers().is_empty());
}

#[test]
fn reach_replay_only_delivers_new_crossings() {
    let model = GameModel::from_bytes(ASSET).unwrap().model;
    let mut timeline = model.timeline();
    let id = timeline
        .schedule(
            0.,
            Activation::immediate(model.motion_by_name("reach").unwrap()),
        )
        .unwrap();
    let mut first = None;
    for (at, count) in [(0.6, 1), (0.6, 0), (0.2, 0), (0.6, 1)] {
        timeline.advance_to(at).unwrap();
        assert_eq!(timeline.events().count(), count);
        for record in timeline.events() {
            let key = record.event;
            let payload = key.skeletal.as_ref().unwrap();
            assert_eq!((record.activation, record.cycle), (id, 0));
            assert_eq!(
                (
                    key.time,
                    key.value.as_str(),
                    payload.int,
                    payload.string.as_str()
                ),
                (0.5, "tap", -3, "override")
            );
        }
        if at == 0.6 {
            let pose = (
                timeline.worlds().to_vec(),
                timeline.frame().positions().to_vec(),
            );
            assert_eq!(first.get_or_insert_with(|| pose.clone()), &pose);
        }
    }
}

const CATALOG: &[u8] = include_bytes!("data/catalog.zzr");
const WEIGHTED: &[u8] = include_bytes!("data/weighted.zzr");

#[test]
fn catalog_rebinds_source_ids_and_distinguishes_registrations() {
    use zipzi_rust::{Lookup::*, ObjectKind::*};
    let model = GameModel::from_bytes(CATALOG).unwrap().model;
    assert!(!model.capabilities().motions);
    assert_eq!(model.canvas().unwrap().pixels_per_unit, 100.);
    assert_eq!(model.parts()[0].runtime_id, "PartHead");
    let eye = model.bind(Parameter, RuntimeId("ParamEyeLOpen")).unwrap();
    assert_eq!(model.bound_id(eye).unwrap(), "eye");
    let mut actor = model.instance();
    actor.set_bound_parameter(eye, Some(0.75)).unwrap();
    actor.sample_layers(&[]).unwrap();
    assert_eq!(actor.parameter("eye"), Some(0.75));
    assert_eq!(model.expressions().len(), 2);
    assert_eq!(
        model.bind(Expression, Name("smile")).unwrap_err().code,
        "AMBIGUOUS_BINDING"
    );
    assert_ne!(
        model.bind(Expression, Id("first")).unwrap(),
        model.bind(Expression, Id("second")).unwrap()
    );
    assert_eq!(
        model.hit_areas().unwrap()[..2]
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        ["", ""]
    );
    assert_eq!(
        model.bind(HitArea, Name("")).unwrap_err().code,
        "EMPTY_LOOKUP"
    );
    let issues = model.hit_issues().collect::<Vec<_>>();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].code, "UNRESOLVED_HIT_MESH");
    assert!(issues[0].message.contains("MissingMesh"));
    let next = GameModel::from_bytes(CATALOG).unwrap().model;
    assert_eq!(next.bound_id(eye).unwrap_err().code, "STALE_HANDLE");
    assert!(next.bind(Parameter, RuntimeId("ParamEyeLOpen")).is_ok());
    let other = GameModel::from_bytes(WEIGHTED).unwrap().model;
    assert_eq!(other.bound_id(eye).unwrap_err().code, "FOREIGN_HANDLE");
    assert!(other.hit_areas().is_none());
    assert_eq!(other.registrations().len(), 2);
    let mut old = ASSET.to_vec();
    old[6] = 1;
    assert!(GameModel::from_bytes(&old)
        .err()
        .unwrap()
        .message
        .contains("zipzi-bake"));
}

#[test]
fn playback_identity_pause_loop_cancel_and_retry_are_transactional() {
    use zipzi_rust::{Interruption, LifecycleKind::*, LoopMode, PlaybackPhase};
    let model = GameModel::from_bytes(WEIGHTED).unwrap().model;
    let h = model.motion_by_name("motion").unwrap();
    let mut a = Activation::immediate(h);
    let mut t = model.timeline();
    for bad in [0., -1., f64::INFINITY, f64::NAN] {
        a.speed = bad;
        assert_eq!(t.schedule(0., a).unwrap_err().code, "INVALID_SPEED");
    }
    a.speed = 2.;
    a.looping = LoopMode::Loop;
    let first = t.schedule(0., a).unwrap();
    a.lane = 1;
    let second = t.schedule(0., a).unwrap();
    let future = t.schedule(3., a).unwrap();
    t.cancel(0.125, future).unwrap();
    t.pause(0.25, first, true).unwrap();
    t.pause(0.75, first, false).unwrap();
    assert_eq!(t.playback(future).unwrap().phase, PlaybackPhase::Queued);
    t.advance(0.).unwrap();
    assert_eq!(
        t.lifecycle()
            .iter()
            .map(|e| (e.activation, e.lane, e.kind))
            .collect::<Vec<_>>(),
        [(first, 0, Started), (second, 1, Started)]
    );
    t.advance(0.25).unwrap();
    assert_eq!(t.lifecycle()[0].kind, Cancelled);
    assert_eq!(t.playback(future).unwrap().phase, PlaybackPhase::Cancelled);
    assert_eq!(
        t.events()
            .map(|e| (e.lane, e.event.skeletal.as_ref().unwrap().int))
            .collect::<Vec<_>>(),
        [(0, 1), (0, 2), (1, 1), (1, 2)]
    );
    let paused = t.playback(first).unwrap();
    assert_eq!(paused.phase, PlaybackPhase::Paused);
    assert_eq!(paused.local, 0.5);
    t.advance(0.25).unwrap();
    assert_eq!(t.playback(first), Some(paused));
    assert_eq!(t.events().count(), 0);
    let saved = t.snapshot();
    t.advance(0.25).unwrap();
    assert_eq!(t.playback(first).unwrap().local, 0.5);
    assert_eq!(
        t.lifecycle()
            .iter()
            .map(|e| (e.activation, e.cycle, e.kind))
            .collect::<Vec<_>>(),
        [(second, 0, Completed)]
    );
    t.restore(&saved).unwrap();
    assert!(t.lifecycle().is_empty());
    t.advance(0.25).unwrap();
    let replacement = t.schedule(0.75, a).unwrap();
    t.advance(0.).unwrap();
    assert_eq!(
        t.lifecycle()
            .iter()
            .map(|e| (e.activation, e.kind))
            .collect::<Vec<_>>(),
        [
            (second, Interrupted(Interruption::ReplacedBy(replacement))),
            (replacement, Started)
        ]
    );
    t.advance(0.01).unwrap();
    assert_eq!(t.lifecycle()[0].kind, Ended);
    t.advance(1.8).unwrap();
    assert_eq!(
        t.lifecycle()
            .iter()
            .filter(|e| e.activation == replacement && e.kind == Completed)
            .count(),
        3
    );
    assert_eq!(
        t.events()
            .filter(|e| e.activation == replacement && e.event.time == 0.)
            .count(),
        3
    );
    let prior = t.lifecycle().to_vec();
    assert!(t.advance_to_with_progress(3., |n, _| n < 3).is_err());
    assert_eq!(t.lifecycle(), prior);
    t.seek(0.1).unwrap();
    assert!(t.lifecycle().is_empty());
    t.advance_to(0.2).unwrap();
    assert_eq!(t.lifecycle()[0].kind, Cancelled);
    t.advance_to(0.2).unwrap();
    assert!(t.lifecycle().is_empty());
}

#[test]
fn first_fractional_display_and_stale_replay_do_not_repeat_lifecycle() {
    use zipzi_rust::LifecycleKind::*;
    let m = GameModel::from_bytes(ASSET).unwrap().model;
    let mut t = m.timeline();
    let a = Activation::immediate(m.motion_by_name("reach").unwrap());
    let first = t.schedule(0., a).unwrap();
    t.advance_to(0.).unwrap();
    assert_eq!(t.lifecycle()[0].kind, Started);
    t.advance_to(1.1).unwrap();
    assert_eq!(
        t.lifecycle()
            .iter()
            .map(|e| (e.activation, e.kind))
            .collect::<Vec<_>>(),
        [(first, Completed), (first, Ended)]
    );
    let next = t.schedule(1.1, a).unwrap();
    t.advance_to(1.1).unwrap();
    assert_eq!(
        t.lifecycle()
            .iter()
            .map(|e| (e.activation, e.kind))
            .collect::<Vec<_>>(),
        [(next, Started)]
    );
    t.stop(1.2, 0).unwrap();
    t.advance_to(1.4).unwrap();
    assert_eq!(
        t.lifecycle().iter().map(|e| e.kind).collect::<Vec<_>>(),
        [Interrupted(zipzi_rust::Interruption::Stopped), Ended]
    );
}

#[test]
fn transparent_registered_mesh_keeps_bounds_order_and_precise_triangles() {
    use zipzi_rust::Vec2;
    let model = GameModel::from_bytes(CATALOG).unwrap().model;
    let mut t = model.timeline();
    assert!(t.pose().is_none());
    t.advance_to(0.).unwrap();
    let pose = t.pose().unwrap();
    assert_eq!(pose.parts().collect::<Vec<_>>(), [("head", 1.)]);
    assert!(pose.draw_bounds().is_none());
    assert_eq!(t.frame().draws().count(), 0);
    assert_eq!(t.frame().dependencies().count(), 0);
    let corner = Vec2::new(1.75, 1.75);
    assert_eq!(
        pose.hits_at(corner)
            .map(|h| h.id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(!pose.contains_exact("a", corner));
    assert!(pose.contains_exact("a", Vec2::new(0.5, 0.5)));
    assert_eq!(
        pose.hits_along(Vec2::new(-1., 1.), Vec2::new(3., 1.))
            .count(),
        2
    );
    assert!(pose.hit("broken").is_none());
    t.advance_hidden_to(0.2).unwrap();
    assert!(t.pose().is_none());
    t.advance_to(0.2).unwrap();
    assert_eq!(t.pose().unwrap().hits(), pose.hits());
    let mut none = GameModel::from_bytes(ASSET).unwrap().model.instance();
    none.sample(0.).unwrap();
    assert!(none.pose().unwrap().hits().is_empty());
}

#[test]
fn weighted_polygon_and_ik_socket_follow_the_published_pose() {
    use zipzi_rust::{BoneChannel, Vec2};
    let m = GameModel::from_bytes(include_bytes!("data/spatial.zzr"))
        .unwrap()
        .model;
    let h = m.motion_by_name("move").unwrap();
    let mut a = m.instance();
    a.select(h).unwrap();
    a.advance_to(0.).unwrap();
    let mut b = a.fork().unwrap();
    let initial = a.pose().unwrap();
    let area = &initial.hits()[0];
    let corner = Vec2::new(3., 3.);
    assert!(area.bounds.contains(corner));
    assert!(!area.contains(corner));
    assert!(area.contains(Vec2::new(2., 2.)));
    assert!(area.intersects(Vec2::new(-1., 0.), Vec2::new(0., 0.)));
    assert!(!area.intersects(corner, corner));
    assert_eq!(
        initial.slots().next().unwrap().1.unwrap().target_id(),
        area.id
    );
    let socket = &initial.sockets()[0];
    assert!((socket.rotation.unwrap() - 110.).abs() < 1e-5);
    assert!((socket.position.y - 2.).abs() < 1e-5);
    a.advance_to(1.).unwrap();
    let moved = a.pose().unwrap();
    assert_eq!(moved.hit(&area.id).unwrap().bounds.max.x, 8.);
    assert!((moved.socket(&socket.id).unwrap().position.x - 2.).abs() < 1e-5);
    a.seek(0.).unwrap();
    assert_eq!(a.pose().unwrap().hits(), initial.hits());
    let large = m.skins().find(|(_, s)| s.name == "large").unwrap().0;
    a.set_skins(&[large]).unwrap();
    a.sample(0.).unwrap();
    let changed = a.pose().unwrap();
    assert!(changed.skins().any(|s| s.name == "large"));
    assert!(changed.hits()[0].contains(corner));
    a.set_attachment(&m.slots()[0].id, None).unwrap();
    a.sample(0.).unwrap();
    assert!(a.pose().unwrap().hits().is_empty());
    assert_eq!(b.pose().unwrap().hits(), initial.hits());
    b.set_bone(&m.bones()[0].id, BoneChannel::ScaleX, Some(-1.))
        .unwrap();
    b.sample(0.).unwrap();
    assert!(b.pose().unwrap().hits()[0].contains(Vec2::new(-1., 1.)));
    assert_eq!(initial.hits()[0].bounds.min.x, 0.);
}

#[test]
fn relative_handoff_respects_range_speed_pause_fades_and_restore() {
    use zipzi_rust::{LifecycleKind, LoopMode, PlaybackPhase};
    let m = GameModel::from_bytes(WEIGHTED).unwrap().model;
    let from = m.motion_by_name("motion").unwrap();
    let to = m.motion_by_name("idle").unwrap();
    for (threshold, count) in [(0.25, 0), (0.75, 2)] {
        let mut t = m.timeline();
        t.set_transition(from, to, Some(0.25)).unwrap();
        let mut a = Activation::new(from);
        a.range = Some((0.25, 0.75));
        a.speed = 2.;
        a.lane = 4;
        a.looping = LoopMode::Loop;
        a.fade_in = Some(0.);
        a.event_threshold = threshold;
        let parent = t.schedule(0., a).unwrap();
        let mut next = Activation::new(to);
        next.fade_out = Some(0.);
        let child = t.queue_after(parent, 0.375, next).unwrap();
        let cancelled = t.queue_after(child, 0., a).unwrap();
        t.cancel(0.125, cancelled).unwrap();
        t.pause(0., parent, true).unwrap();
        t.pause(0.125, parent, false).unwrap();
        t.advance(0.).unwrap();
        assert_eq!(t.layers()[0].time, 0.25);
        t.advance(0.125).unwrap();
        assert_eq!(t.playback(child).unwrap().phase, PlaybackPhase::Queued);
        assert_eq!(
            t.playback(cancelled).unwrap().phase,
            PlaybackPhase::Cancelled
        );
        assert_eq!(t.lifecycle().last().unwrap().kind, LifecycleKind::Cancelled);
        t.advance(0.0625).unwrap();
        assert_eq!(t.playback(child).unwrap().lane, 4);
        assert_eq!(t.playback(child).unwrap().weight, 0.);
        assert!(t
            .lifecycle()
            .iter()
            .any(|e| e.activation == child && e.kind == LifecycleKind::Started));
        let mut restored = t.fork().unwrap();
        for c in [&mut t, &mut restored] {
            c.advance(0.0625).unwrap();
            assert_eq!(c.playback(parent).unwrap().fade_out, 0.5);
            assert_eq!(c.events().count(), count);
            assert_eq!(c.frame_events().count(), count);
            assert!(c.playback(child).unwrap().weight > 0.);
        }
        assert_eq!(t.playback(parent), restored.playback(parent));
        assert_eq!(
            t.pose().unwrap().slots().next(),
            restored.pose().unwrap().slots().next()
        );
        assert_eq!(t.frame().positions(), restored.frame().positions());
    }
}

#[test]
fn attachment_threshold_and_part_release_use_current_pose() {
    use zipzi_rust::{Lookup, LoopMode, ObjectKind};
    let m = GameModel::from_bytes(ASSET).unwrap().model;
    let head = m
        .bind(ObjectKind::Part, Lookup::Id(&m.parts()[0].id))
        .unwrap();
    for (threshold, visible) in [(0.25, false), (0.75, true)] {
        let mut t = m.timeline();
        let mut a = Activation::immediate(m.motion_by_name("reach").unwrap());
        a.looping = LoopMode::Loop;
        a.attachment_threshold = threshold;
        a.weight = 0.5;
        t.schedule(0., a).unwrap();
        t.set_part_opacity(0.25, head, Some(0.125)).unwrap();
        t.set_part_opacity(0.75, head, None).unwrap();
        t.advance(0.).unwrap();
        t.advance(0.5).unwrap();
        assert_eq!(t.frame().draws().next().unwrap().appearance.opacity, 0.125);
        assert_eq!(t.pose().unwrap().parts().next().unwrap().1, 0.125);
        t.advance(0.25).unwrap();
        assert_eq!(t.frame().draws().next().unwrap().appearance.opacity, 1.);
        t.advance(0.25).unwrap();
        assert_eq!(
            t.pose().unwrap().slots().next().unwrap().1.is_some(),
            visible
        );
    }
}

#[test]
fn expression_switch_and_release_fade_against_the_current_input() {
    use zipzi_rust::{ExpressionTransition::*, Lookup, ObjectKind};
    let m = GameModel::from_bytes(CATALOG).unwrap().model;
    let smile = m.bind(ObjectKind::Expression, Lookup::Id("first")).unwrap();
    let other = m
        .bind(ObjectKind::Expression, Lookup::Id("second"))
        .unwrap();
    let mut t = m.timeline();
    t.switch_expression(0., Some(smile), Fade).unwrap();
    t.switch_expression(0.5, Some(other), Immediate).unwrap();
    t.switch_expression(1., None, Fade).unwrap();
    for (at, expected) in [
        (0., 0.25),
        (0.125, 0.5),
        (0.25, 0.75),
        (0.5, 0.75),
        (1., 0.75),
        (1.25, 0.5),
        (1.5, 0.25),
        (0.125, 0.5),
    ] {
        t.advance_to(at).unwrap();
        let actual = t.parameter("eye").unwrap();
        assert!((actual - expected).abs() < 1e-6, "{at}: {actual}");
    }
}

#[test]
#[ignore = "set ZIPZI_HOST_PACKAGES to the directory of three freshly baked host packages"]
fn first_host_catalog_and_multilayer_replay() {
    use zipzi_rust::{Lookup, ObjectKind};
    let root = std::path::PathBuf::from(std::env::var_os("ZIPZI_HOST_PACKAGES").unwrap());
    for (name, count) in [("rin", 15), ("rin-portrait", 24), ("bastion-portrait", 22)] {
        let game = GameModel::load(&root.join(name)).unwrap().0;
        let model = game.model;
        assert_eq!(model.motions().len(), count);
        let mut actor = model.instance();
        for (h, m) in model.motions() {
            actor.select(h).unwrap();
            actor.sample(m.duration() * 0.4).unwrap();
            assert!(actor.pose().unwrap().hits().is_empty());
        }
        let mut t = model.interactive_timeline(23);
        for (lane, (h, _)) in model.motions().take(2).enumerate() {
            let mut a = Activation::immediate(h);
            a.lane = lane as u32;
            a.weight = 0.75;
            t.schedule(0., a).unwrap();
        }
        if name == "rin-portrait" {
            let entries = model.expressions();
            assert_eq!(model.expression_registrations().len(), 14);
            assert_eq!(entries.len(), 7);
            assert_eq!(
                entries
                    .iter()
                    .map(|e| &e.name)
                    .collect::<std::collections::HashSet<_>>()
                    .len(),
                7
            );
            assert_eq!(
                model
                    .bind(ObjectKind::Expression, Lookup::Name("e_kaixin"))
                    .unwrap_err()
                    .code,
                "AMBIGUOUS_BINDING"
            );
            let eye = model
                .bind(ObjectKind::Parameter, Lookup::RuntimeId("ParamEyeLOpen"))
                .unwrap();
            t.set_bound_parameter(0., eye, Some(0.4)).unwrap();
            t.advance_to(0.1).unwrap();
            assert_eq!(t.parameter(model.bound_id(eye).unwrap()), Some(0.4));
            t.set_bound_parameter(0.2, eye, None).unwrap();
        }
        t.advance_to(0.25).unwrap();
        let saved = t.snapshot();
        let expected = t.advance_to(0.6).unwrap().positions().to_vec();
        let worlds = t.worlds().to_vec();
        t.restore(&saved).unwrap();
        t.advance_hidden_to(0.6).unwrap();
        assert_eq!(t.advance_to(0.6).unwrap().positions(), expected);
        assert_eq!(t.worlds(), worlds);
    }
}

#[test]
fn portable_engine_replay() {
    use serde_json::{json, Value};
    use zipzi_rust::{Lookup, ObjectKind, Vec2};

    let replay: Value =
        serde_json::from_str(include_str!("../../../fixtures/playback/replay.json")).unwrap();
    assert_eq!(replay["clock"], "timeline.advance_to");
    let tolerance = replay["tolerance"].as_f64().unwrap();
    let near = |v: f64, expected: &Value| {
        assert!(
            (v - expected.as_f64().unwrap()).abs() <= tolerance,
            "{v} != {expected}"
        )
    };
    for case in replay["cases"].as_array().unwrap() {
        let bytes: &[u8] = match case["package"].as_str().unwrap() {
            "reach.zzr" => ASSET,
            "weighted.zzr" => WEIGHTED,
            "spatial.zzr" => include_bytes!("data/spatial.zzr"),
            "catalog.zzr" => CATALOG,
            other => panic!("Unknown replay model {other}"),
        };
        let model = GameModel::from_bytes(bytes).unwrap().model;
        let mut clock = model.timeline();
        if let Some(motion) = case["motion"].as_str() {
            clock
                .schedule(
                    0.,
                    Activation::immediate(model.motion_by_name(motion).unwrap()),
                )
                .unwrap();
        }
        for input in case["inputs"].as_array().into_iter().flatten() {
            let binding = model
                .bind(
                    ObjectKind::Parameter,
                    Lookup::RuntimeId(input["runtime_id"].as_str().unwrap()),
                )
                .unwrap();
            clock
                .set_bound_parameter(
                    input["time"].as_f64().unwrap(),
                    binding,
                    Some(input["value"].as_f64().unwrap() as f32),
                )
                .unwrap();
        }
        for step in case["steps"].as_array().unwrap() {
            clock.advance_to(step["time"].as_f64().unwrap()).unwrap();
            let pose = clock.pose().unwrap();
            let received = clock.events().map(|e| json!({"activation":e.activation,"lane":e.lane,"cycle":e.cycle,"key":e.event})).collect::<Vec<_>>();
            let expected = step["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|name| replay["events"][name.as_str().unwrap()].clone())
                .collect::<Vec<_>>();
            assert_eq!(received, expected, "{step}");
            if let Some(params) = step["parameters"].as_object() {
                for (id, value) in params {
                    near(clock.parameter(id).unwrap().into(), value);
                }
            }
            if let Some(p) = step["point"].as_array() {
                let point = Vec2::new(p[0].as_f64().unwrap() as f32, p[1].as_f64().unwrap() as f32);
                let hits = pose
                    .hits_at(point)
                    .map(|h| h.id.as_str())
                    .collect::<Vec<_>>();
                assert_eq!(json!(hits), step["hits"]);
            }
            if let Some(s) = step.get("socket") {
                let socket = pose.socket(s["id"].as_str().unwrap()).unwrap();
                near(socket.position.x.into(), &s["xy"][0]);
                near(socket.position.y.into(), &s["xy"][1]);
                near(socket.rotation.unwrap(), &s["degrees"]);
            }
        }
    }
}

#[test]
fn playback_windows_preserve_exact_ticks_and_finish_on_the_last_key() {
    use zipzi_rust::{LifecycleKind, LoopMode, PlaybackPhase};
    let m = GameModel::from_bytes(WEIGHTED).unwrap().model;
    for (start, span) in [(0.3, 12. / 60.), (23. / 60., 7. / 60.)] {
        let mut a = Activation::immediate(m.motion_by_name("motion").unwrap());
        a.range = Some((start, 0.5));
        for looping in [LoopMode::Once, LoopMode::Loop] {
            a.looping = looping;
            let mut t = m.timeline();
            let id = t.schedule(0., a).unwrap();
            t.advance(0.).unwrap();
            t.advance(span).unwrap();
            assert_eq!(t.playback(id).unwrap().local, 0.5);
            assert_eq!(t.playback(id).unwrap().cycle, 0);
            assert_eq!(t.events().count(), 2);
            if looping == LoopMode::Once {
                assert_eq!(t.playback(id).unwrap().phase, PlaybackPhase::Ended);
                assert_eq!(t.lifecycle()[0].kind, LifecycleKind::Completed);
            } else {
                assert!(t.lifecycle().is_empty());
                t.advance(1. / 60.).unwrap();
                assert_eq!(t.lifecycle()[0].kind, LifecycleKind::Completed);
                let next = t
                    .queue_after(
                        id,
                        0.,
                        Activation::immediate(m.motion_by_name("idle").unwrap()),
                    )
                    .unwrap();
                t.advance((span * 60. - 2.) / 60.).unwrap();
                assert_eq!(t.playback(next).unwrap().phase, PlaybackPhase::Queued);
                t.advance(1. / 60.).unwrap();
                assert_eq!(t.playback(next).unwrap().phase, PlaybackPhase::Playing);
                assert_eq!(t.events().count(), 2);
            }
        }
    }
}

mod handoffs {
    use super::*;
    use zipzi_rust::{
        CompiledModel, Interruption,
        LifecycleKind::*,
        LoopMode,
        PlaybackPhase::{self, FadingOut, Paused, Playing, Queued},
    };

    fn weighted() -> (CompiledModel, Activation, Activation) {
        let m = GameModel::from_bytes(WEIGHTED).unwrap().model;
        let mut a = Activation::immediate(m.motion_by_name("motion").unwrap());
        a.range = Some((0., 0.5));
        a.looping = LoopMode::Loop;
        let b = Activation::immediate(m.motion_by_name("idle").unwrap());
        (m, a, b)
    }

    #[test]
    fn once_finishes_on_its_last_two_keys_after_off_grid_start() {
        let (m, mut a, b) = weighted();
        a.looping = LoopMode::Once;
        let mut t = m.timeline();
        let id = t.schedule(0.059, a).unwrap();
        let next = t.queue_after(id, 0., b).unwrap();
        t.advance(0.059).unwrap();
        let mut before = t.fork().unwrap();
        let prior = (0.059_f64 + 0.5).next_down();
        before.advance(prior - before.time()).unwrap();
        assert_eq!(before.time(), prior);
        assert_eq!(before.events().count(), 0);
        assert_eq!(before.playback(next).unwrap().phase, Queued);
        t.advance(0.5).unwrap();
        assert_eq!(t.playback(id).unwrap().local, 0.5);
        assert_eq!(t.events().count(), 2);
        assert_eq!(
            t.lifecycle().iter().map(|e| e.kind).collect::<Vec<_>>(),
            [
                Interrupted(Interruption::ReplacedBy(next)),
                Completed,
                Ended,
                Started
            ]
        );
        assert_eq!(t.playback(next).unwrap().phase, Playing);
    }

    #[test]
    fn off_grid_start_keeps_interior_keys_in_sync_with_overlap() {
        let (m, mut a, b) = weighted();
        a.range = Some((0., 0.75));
        let mut t = m.timeline();
        let id = t.schedule(0.059, a).unwrap();
        let next = t.queue_after(id, 0.25, b).unwrap();
        t.advance(0.059).unwrap();
        t.advance(0.5).unwrap();
        assert_eq!(t.events().count(), 2);
        assert_eq!(t.playback(next).unwrap().phase, Playing);
    }

    #[test]
    fn scaled_seam_and_its_neighbors_have_distinct_deliveries() {
        let (m, mut a, _) = weighted();
        a.range = Some((0., 0.3));
        a.speed = 1.5;
        let seam = 12. / 60_f64;
        for dt in [seam.next_down(), seam, seam.next_up()] {
            let mut t = m.timeline();
            let id = t.schedule(0., a).unwrap();
            t.advance(0.).unwrap();
            t.advance(dt).unwrap();
            let p = t.playback(id).unwrap();
            assert_eq!(p.cycle, u64::from(dt > seam));
            assert_eq!(p.local == 0.3, dt == seam);
            assert_eq!(t.events().count(), usize::from(dt > seam));
            assert_eq!(t.lifecycle().len(), usize::from(dt > seam));
        }
    }

    #[test]
    fn third_handoff_uses_the_same_boundary_as_the_final_key() {
        let (m, mut a, b) = weighted();
        a.range = Some((0.3, 0.5));
        let mut t = m.timeline();
        let id = t.schedule(0., a).unwrap();
        t.advance(0.).unwrap();
        t.advance(0.5).unwrap();
        let next = t.queue_after(id, 0., b).unwrap();
        t.advance(0.1).unwrap();
        assert_eq!(t.events().count(), 2);
        assert_eq!(t.playback(next).unwrap().phase, Playing);
    }

    #[test]
    fn cancelling_before_the_handoff_leaves_the_parent_playing() {
        let (m, a, b) = weighted();
        let mut t = m.timeline();
        let id = t.schedule(0., a).unwrap();
        let next = t.queue_after(id, 0., b).unwrap();
        let at = 31. / 60.;
        t.cancel(at, next).unwrap();
        t.advance_to(at).unwrap();
        assert_eq!(t.playback(id).unwrap().phase, Playing);
        assert_eq!(t.playback(next).unwrap().phase, PlaybackPhase::Cancelled);
        assert_eq!(t.lifecycle().last().unwrap().kind, Cancelled);
        assert!(!t
            .lifecycle()
            .iter()
            .any(|e| e.activation == next && e.kind == Started));
    }

    #[test]
    fn cancelling_a_published_successor_does_not_revive_the_parent() {
        let (m, a, b) = weighted();
        let mut t = m.timeline();
        let id = t.schedule(0., a).unwrap();
        let next = t.queue_after(id, 0., b).unwrap();
        let at = 31. / 60.;
        t.advance_to(at).unwrap();
        assert!(t
            .lifecycle()
            .iter()
            .any(|e| e.activation == next && e.kind == Started));
        assert_eq!(t.playback(id).unwrap().phase, FadingOut);
        let mut copy = t.fork().unwrap();
        copy.advance(0.).unwrap();
        for clock in [&mut t, &mut copy] {
            clock.cancel(at, next).unwrap();
            clock.advance_to(at).unwrap();
            assert_eq!(clock.playback(id).unwrap().phase, FadingOut);
            assert_eq!(
                clock
                    .lifecycle()
                    .iter()
                    .map(|e| (e.activation, e.kind))
                    .collect::<Vec<_>>(),
                [(next, Interrupted(Interruption::Cancelled)), (next, Ended)]
            );
            assert_eq!(clock.events().count(), 0);
            clock.seek(at).unwrap();
            assert_eq!(clock.playback(next).unwrap().phase, PlaybackPhase::Ended);
            assert!(clock.lifecycle().is_empty());
            clock.advance_to(0.6).unwrap();
            assert_eq!(clock.active_motions().count(), 0);
        }
    }

    #[test]
    fn pause_waiting_successor_freezes_its_first_sample_until_resumed() {
        let (m, a, b) = weighted();
        let mut t = m.timeline();
        let id = t.schedule(0., a).unwrap();
        let next = t.queue_after(id, 0., b).unwrap();
        t.pause(0.3, next, true).unwrap();
        t.pause(0.7, next, false).unwrap();
        t.advance_to(0.4).unwrap();
        let mut copy = t.fork().unwrap();
        for clock in [&mut t, &mut copy] {
            clock.advance_to(0.6).unwrap();
            let p = clock.playback(next).unwrap();
            assert_eq!((p.phase, p.local), (Paused, 0.));
            clock.advance_to(0.8).unwrap();
            let p = clock.playback(next).unwrap();
            assert_eq!((p.phase, p.local), (Playing, 0.1));
        }
    }
}
