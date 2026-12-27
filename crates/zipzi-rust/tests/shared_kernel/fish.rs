//! Real-model gate. See docs/archive/plans/fish-rig-regression.md for the fixture and stimulus.
use std::{
    collections::{HashMap, HashSet},
    io::{BufWriter, Write},
};
use zipzi_animation::MotionPreview;
use zipzi_core::{
    document::CursorPreviewAxis,
    skeleton::{BoneWorld, Inherit},
};
use zipzi_rust::{GameModel, Model};
use zipzi_sdk::Snapshot;

const ORIGINAL_PEAKS: [f64; 2] = [982.223736, 1054.551411];
const CORRECTED_PEAKS: [f64; 2] = [380.035622, 392.483363];
const CORRECTED: &str = "ZIPZI_FISH_CORRECTED_PROJECT";

#[test]
#[ignore = "requires the local dual-chain project in ZIPZI_FISH_PROJECT"]
fn fish_dual_chain() {
    run_fish("ZIPZI_FISH_PROJECT", 135, ORIGINAL_PEAKS)
}

#[test]
#[ignore = "requires the local converted project in ZIPZI_FISH_SINGLE_PROJECT"]
fn fish_single_chain() {
    run_fish("ZIPZI_FISH_SINGLE_PROJECT", 74, ORIGINAL_PEAKS)
}

#[test]
#[ignore = "requires the corrected single chain in ZIPZI_FISH_CORRECTED_PROJECT"]
fn fish_corrected_drivers() {
    run_fish(CORRECTED, 74, CORRECTED_PEAKS)
}

#[test]
#[ignore = "requires the corrected dual reference in ZIPZI_FISH_DUAL_REFERENCE"]
fn fish_driver_reference() {
    run_fish("ZIPZI_FISH_DUAL_REFERENCE", 135, CORRECTED_PEAKS)
}

#[test]
#[ignore = "requires the corrected single chain in ZIPZI_FISH_CORRECTED_PROJECT"]
fn fish_corrected_cursor() {
    let path = std::fs::canonicalize(std::env::var_os(CORRECTED).expect(CORRECTED)).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let source = Model::open(&path, tmp.path()).unwrap();
    let doc = source.document();
    let bindings = doc.cursor_bindings();
    for (x, y) in [(1., 0.), (1., -1.), (-1., -1.), (1., 1.), (-1., 1.)] {
        let mut preview = MotionPreview::new(doc);
        for f in 0..=30 {
            let t = f as f32 / 60.;
            let ramp = ((f as f32 - 9.) / 10.).clamp(0., 1.);
            for (id, binding) in &bindings {
                let value = match binding.axis {
                    CursorPreviewAxis::X => x,
                    CursorPreviewAxis::Y => y,
                    _ => continue,
                };
                let mapping = doc.cursor_mapping(id, *binding).unwrap();
                preview
                    .schedule_parameter_input(id, t, mapping.sample(|_| value * ramp))
                    .unwrap();
            }
            preview.advance_to_with_progress(t, |_, _| true).unwrap();
        }
        let read = |name: &str| {
            preview.snapshot().parameters[&doc.parameter_by_runtime_id(name).unwrap().id]
        };
        // Dropping the cursor bindings would make a stationary rig pass the gap check.
        for axis in ["AngleX", "AngleZ", "PositionX", "PositionZ"] {
            assert_eq!(read(axis), x * 30.);
        }
        for axis in ["AngleY", "PositionY"] {
            assert_eq!(read(axis), y * 30.);
        }
        for control in ["ParamBodyAngleRX", "ParamBodyAngleX2", "HipAngleX2"] {
            assert_eq!(read(control), read(&format!("Bone{control}")));
        }
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        let full = preview.evaluate_observation(Some(&mut pose), None).unwrap();
        // Compare the physical root with the same skin-space point carried
        // through the actual parent lattice. A straight bone need not follow
        // the rest of the non-linear Warp.
        for (root, target) in [
            ("sim_bangs_C_0", "Warp63"),
            ("sim_bh_L_outer_0", "ArtMesh178"),
            ("sim_bh_R_outer_0", "ArtMesh179"),
            ("sim_ear_L_0", "Warp160"),
            ("sim_ear_R_0", "Warp163"),
            ("sim_tail_0", "ArtMesh740"),
        ] {
            let i = doc
                .bone_order()
                .iter()
                .position(|id| doc.bone(id).unwrap().name == root)
                .unwrap();
            let id = doc
                .transform_order()
                .iter()
                .find(|id| doc.transform(id).unwrap().name == target)
                .or_else(|| {
                    doc.mesh_order()
                        .iter()
                        .find(|id| doc.mesh(id).unwrap().name == target)
                })
                .unwrap();
            let parent = doc
                .transform(id)
                .map(|t| t.parent())
                .unwrap_or_else(|| doc.mesh(id).unwrap().parent());
            let warp = &doc.transform(parent).unwrap().warp;
            let deformer = full.deformers.iter().find(|d| d.id == parent).unwrap();
            let points = deformer
                .points
                .iter()
                .flat_map(|p| [p.x, p.y])
                .collect::<Vec<_>>();
            let basis =
                BoneWorld::skin_reference(doc.geometry_skinning(id).unwrap().reference.unwrap());
            let [u, v] = basis.inverse_point(pose.skin_worlds[i].origin).unwrap();
            let mut projected = [0.; 2];
            zipzi_core::deformers::warp_points(
                warp.rows as i32,
                warp.columns as i32,
                warp.quad,
                &points,
                &[u as f32, v as f32],
                &mut projected,
                1,
            );
            let [a, b] = pose.worlds[i].origin;
            let gap = (a - f64::from(projected[0])).hypot(b - f64::from(projected[1]));
            assert!(gap < 70., "{root} at cursor ({x}, {y}): {gap}");
        }
    }
}

fn run_fish(env: &str, native_bones: usize, [turn, mix]: [f64; 2]) {
    let mut elapsed = std::time::Duration::ZERO;
    let path = std::fs::canonicalize(std::env::var_os(env).expect(env)).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let source = Model::open(&path, tmp.path()).unwrap();
    let doc = source.document();
    let snapshot = Snapshot::new(doc.clone(), source.resources().clone()).unwrap();
    let model = snapshot.compile_playback().unwrap();
    let pivots: Vec<_> = model
        .bones()
        .iter()
        .filter(|b| b.inherit == Inherit::Direction)
        .collect();
    assert_eq!(pivots.len(), 99);
    assert!(pivots.iter().all(|b| b.length == 0.));
    assert_eq!(model.bones().len(), native_bones + pivots.len());
    assert_eq!(doc.transform_order().len(), 723);
    let mut targets = HashSet::new();
    let mut direct = 0;
    for id in doc.mesh_order() {
        let mesh = doc.mesh(id).unwrap();
        if mesh.skinning.is_some() {
            targets.insert(id.as_str());
            direct += 1;
        }
        let mut node = id.as_str();
        while let Some(parent) = doc.scene_deformer_parent(node).filter(|id| !id.is_empty()) {
            if doc
                .transform(parent)
                .is_some_and(|t| t.warp_skinning.is_some())
            {
                targets.insert(id.as_str());
                break;
            }
            node = parent;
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
        ("turn", 58, turn),
        ("mix", 74, mix),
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
