//! Real-model gate. See docs/plans/fish-rig-regression.md for the fixture and stimulus.
use std::{
    collections::{HashMap, HashSet},
    io::{BufWriter, Write},
};
use zipzi_animation::MotionPreview;
use zipzi_rust::{GameModel, Model};
use zipzi_sdk::Snapshot;

#[test]
#[ignore = "requires the local dual-chain project in ZIPZI_FISH_PROJECT"]
fn fish_dual_chain() {
    run_fish("ZIPZI_FISH_PROJECT", 135)
}

#[test]
#[ignore = "requires the local converted project in ZIPZI_FISH_SINGLE_PROJECT"]
fn fish_single_chain() {
    run_fish("ZIPZI_FISH_SINGLE_PROJECT", 74)
}

fn run_fish(env: &str, bones: usize) {
    let mut elapsed = std::time::Duration::ZERO;
    let path = std::fs::canonicalize(std::env::var_os(env).expect(env)).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let source = Model::open(&path, tmp.path()).unwrap();
    let doc = source.document();
    let snapshot = Snapshot::new(doc.clone(), source.resources().clone()).unwrap();
    let model = snapshot.compile_playback().unwrap();
    assert_eq!(model.bones().len(), bones);
    let mut targets = HashSet::new();
    let mut direct = 0;
    for id in doc.mesh_order() {
        let mesh = doc.mesh(id).unwrap();
        if mesh.skinning.is_some() {
            targets.insert(id.as_str());
            direct += 1;
        }
        let mut parent = mesh.parent();
        while let Some(t) = doc.transform(parent) {
            if t.warp_skinning.is_some() {
                targets.insert(id.as_str());
                break;
            }
            parent = t.parent();
        }
    }
    assert_eq!((direct, targets.len()), (63, 128));
    let warp_count = doc
        .transform_order()
        .iter()
        .filter(|id| doc.transform(id).unwrap().warp_skinning.is_some())
        .count();
    assert_eq!(warp_count, 10);
    model.instance().advance_to(0.).unwrap();
    eprintln!("SDK first frame OK");
    let package = source.bake(&Default::default()).unwrap();
    let game = GameModel::from_bytes(&package.bytes).unwrap();
    eprintln!("Game decoded");
    // Local only. Never overwrite the accepted geometry with a later run.
    let mut capture = std::env::var_os("ZIPZI_FISH_CAPTURE").map(|path| {
        let mut out = BufWriter::new(std::fs::File::create_new(path).unwrap());
        writeln!(out, "case,frame,mesh_id,vertex_id,x,y").unwrap();
        out
    });
    let mut total = 0;
    // Independent geometry checkpoints catch drift shared by all three evaluators.
    for (test, peak_frame, expected_peak) in [
        ("turn", 58, 982.223736),
        ("mix", 74, 1054.551411),
        ("ear", 60, 274.068374),
    ] {
        let mut initial = HashMap::new();
        let mut sdk = model.timeline();
        let mut player = game.model.timeline();
        sdk.capture_motion_fields(true);
        player.capture_motion_fields(true);
        let mut preview = MotionPreview::new(doc);
        let mut replay = None;
        let mut preview_replay = None;
        let mut actor = model.instance();
        let mut baked_actor = game.model.instance();
        for f in 0..=90 {
            let t = f as f64 / 60.;
            let v = match f {
                0..=9 => 0.,
                10..=19 => (f - 9) as f32 / 10.,
                20..=34 => 1.,
                35..=46 => 1. - (f - 34) as f32 / 6.,
                47..=59 => -1.,
                60..=69 => -1. + (f - 59) as f32 / 10.,
                _ => 0.,
            };
            let inputs: &[(&str, f32)] = match test {
                "turn" => &[("AngleX", 30.)],
                "ear" => &[("ParamBrowRY", 1.), ("ParamBrowLY", -1.)],
                _ => &[
                    ("ParamBrowRY", 1.),
                    ("ParamBrowLY", -1.),
                    ("AngleX", 28.),
                    ("AngleY", -12.),
                    ("AngleZ", 18.),
                    ("PositionX", -19.),
                    ("PositionY", 8.),
                    ("PositionZ", -5.),
                    ("LeanInput", 6.),
                    ("ParamBreath", v),
                    ("ParamBodyAngleX", 15.),
                    ("ParamBodyAngleY", -10.),
                    ("ParamBodyAngleZ", 8.),
                    ("ParamAngleX", 17.),
                    ("ParamAngleY", 13.),
                    ("ParamAngleZ", -11.),
                ],
            };
            for &(name, amp) in inputs {
                let key = &doc.parameter_by_runtime_id(name).unwrap().id;
                actor.set_parameter(key, Some(v * amp)).unwrap();
                baked_actor.set_parameter(key, Some(v * amp)).unwrap();
                sdk.schedule_parameter_input(t, key, v * amp).unwrap();
                player.schedule_parameter_input(t, key, v * amp).unwrap();
                preview
                    .schedule_parameter_input(key, t as f32, v * amp)
                    .unwrap();
            }
            // The unscheduled Instance has a different initial integration step.
            // Compare it only with its own decoded package counterpart.
            let raw = actor.advance_to(t).unwrap();
            let baked = baked_actor.advance_to(t).unwrap();
            assert!(
                raw.positions() == baked.positions(),
                "{test} {f}: raw playback"
            );
            preview
                .advance_to_with_progress(t as f32, |_, _| true)
                .unwrap();
            let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
            let full = preview.evaluate_observation(Some(&mut pose), None).unwrap();
            let visible = preview.evaluate_drawables().unwrap();
            let start = std::time::Instant::now();
            sdk.advance_to(t).unwrap();
            elapsed += start.elapsed();
            let a = sdk.frame();
            assert_eq!(sdk.worlds(), pose.worlds, "{test} {f}: preview rig");
            assert!(a
                .parameters()
                .all(|(k, v)| preview.snapshot().parameters[k] == v));
            if test == "turn" && f == 15 {
                let param = &doc.parameter_by_runtime_id("ParamAngleX").unwrap().id;
                assert!((preview.snapshot().parameters[param] - 13.912818).abs() < 1e-4);
            }
            if test == "ear" && f == 30 {
                let param = &doc.parameter_by_runtime_id("LControl").unwrap().id;
                assert!((preview.snapshot().parameters[param] - 0.99328744).abs() < 1e-5);
            }
            let b = player.advance_to(t).unwrap();
            assert_eq!(a.spring_offsets().count(), 44);
            assert!(a.spring_offsets().eq(b.spring_offsets()));
            assert!(a.parameters().eq(b.parameters()));
            assert_eq!(a.draws().len(), b.draws().len());
            assert_eq!(a.dependencies().len(), b.dependencies().len());
            let mut seen = HashSet::new();
            let mut peak = 0f64;
            for (x, y) in a
                .draws()
                .chain(a.dependencies())
                .zip(b.draws().chain(b.dependencies()))
            {
                assert_eq!(x.id, y.id);
                if !targets.contains(x.id) {
                    continue;
                }
                assert!(seen.insert(x.id));
                assert_eq!(x.positions.len(), y.positions.len());
                let z = full.drawables.iter().find(|d| d.id == x.id).unwrap();
                assert_eq!(x.positions.len(), z.positions.len());
                assert!(
                    x.positions == y.positions && x.positions == z.positions,
                    "{test} {f}: mesh {}",
                    x.id
                );
                let shown = visible.drawables.iter().find(|d| d.id == x.id).unwrap();
                if shown.visible {
                    assert!(
                        shown.positions == x.positions,
                        "{test} {f}: visible {}",
                        x.id
                    );
                }
                if f == 0 {
                    initial.insert(x.id.to_owned(), x.positions.to_vec());
                } else if f == peak_frame {
                    let start = &initial[x.id];
                    assert_eq!(x.positions.len(), start.len());
                    for (p, q) in x.positions.iter().zip(start) {
                        peak = peak.max(f64::from(p.x - q.x).hypot(f64::from(p.y - q.y)));
                    }
                }
                total += x.positions.len();
                if let Some(out) = &mut capture {
                    let ids = &doc.mesh(x.id).unwrap().vertex_ids;
                    assert_eq!(ids.len(), x.positions.len());
                    for (id, p) in ids.iter().zip(x.positions) {
                        writeln!(out, "{test},{f},{},{id},{},{}", x.id, p.x, p.y).unwrap();
                    }
                }
            }
            assert_eq!(seen, targets);
            if f == peak_frame {
                assert!(
                    (peak - expected_peak).abs() < 0.01,
                    "{test} {f}: displacement {peak}"
                );
            }
            if f == 28 {
                replay = Some(a.positions().to_vec());
                preview_replay = Some(
                    full.drawables
                        .into_iter()
                        .filter(|d| targets.contains(d.id.as_str()))
                        .map(|d| (d.id, d.positions))
                        .collect::<HashMap<_, _>>(),
                );
            }
        }
        let preview_expected = preview_replay.unwrap();
        preview.seek(28. / 60.).unwrap();
        for d in preview
            .evaluate_drawables_including_hidden()
            .unwrap()
            .drawables
        {
            if let Some(expected) = preview_expected.get(&d.id) {
                assert!(d.positions == *expected, "{test}: preview seek {}", d.id);
            }
        }
        let expected = replay.unwrap();
        for timeline in [&mut sdk, &mut player] {
            let frame = timeline.seek(28. / 60.).unwrap();
            assert!(frame.positions() == expected, "{test}: seek");
            timeline.seek(0.).unwrap();
            assert!(
                timeline.advance_to(28. / 60.).unwrap().positions() == expected,
                "{test}: replay"
            );
        }
        eprintln!("{test}: 91 frames, seek and replay OK");
    }
    assert_eq!(total, 3908814);
    if let Some(mut out) = capture {
        out.flush().unwrap();
    }
    eprintln!("SDK advance mean {:?} per frame", elapsed / 273);
}
